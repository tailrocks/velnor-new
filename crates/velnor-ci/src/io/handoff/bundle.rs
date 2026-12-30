// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use tar::{Archive, Builder, EntryType, HeaderMode};

use crate::error::CiError;
use crate::handoff::{
    CARGO_TREES, EntryKind, PUBLIC_ARCHIVES, REGISTRY_TREES, Target, classify, public_registry,
};
use crate::io::release_assets::hex;

use super::public_archives;

const MAX_BYTES: u64 = crate::handoff::MAX_COPY_BYTES;
const MAX_ENTRIES: u64 = 2_000_000;
const ATTEMPTS: u32 = 16;
const COMPRESSION_LEVEL: i32 = 3;

pub(super) fn anonymous_file(temp: &Path) -> Result<File, CiError> {
    for attempt in 0..ATTEMPTS {
        let path = temp.join(format!(".{}-{attempt}", super::unique("velnor-handoff")));
        match OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
        {
            Ok(file) => {
                fs::remove_file(&path)
                    .map_err(|e| CiError::new(format!("cannot unlink {}: {e}", path.display())))?;
                return Ok(file);
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => {
                return Err(CiError::new(format!(
                    "cannot create {}: {e}",
                    path.display()
                )));
            }
        }
    }
    Err(CiError::new(format!(
        "cannot create a scratch file under {}",
        temp.display()
    )))
}

pub(super) fn sha256_reader(mut reader: impl Read) -> io::Result<String> {
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; 1 << 16];
    loop {
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            return Ok(hex(&hasher.finalize()));
        }
        hasher.update(&buffer[..read]);
    }
}

pub(super) fn sha256_file(path: &Path) -> Result<String, CiError> {
    File::open(path)
        .and_then(sha256_reader)
        .map_err(|e| CiError::new(format!("cannot read {}: {e}", path.display())))
}

pub(super) struct AssetFile<'a> {
    pub(super) name: &'a str,
    pub(super) file: &'a Path,
}

pub(super) fn build(stage: &Path, assets: &[AssetFile<'_>], temp: &Path) -> Result<File, CiError> {
    let mut builder = Builder::new(compressor(temp)?);
    builder.mode(HeaderMode::Deterministic);
    builder.follow_symlinks(false);
    add_stage(&mut builder, stage)?;
    add_public_archives(&mut builder, stage)?;
    for (index, asset) in assets.iter().enumerate() {
        builder
            .append_path_with_name(asset.file, format!("assets/{index}/{}", asset.name))
            .map_err(|e| CiError::new(format!("cannot bundle {}: {e}", asset.file.display())))?;
    }
    let mut file = builder
        .into_inner()
        .and_then(zstd::stream::write::Encoder::finish)
        .map_err(|e| CiError::new(format!("cannot finish the bundle: {e}")))?;
    file.seek(SeekFrom::Start(0))
        .map_err(|e| CiError::new(format!("cannot rewind the bundle: {e}")))?;
    Ok(file)
}

fn compressor(temp: &Path) -> Result<zstd::stream::write::Encoder<'static, File>, CiError> {
    let fail = |e: io::Error| CiError::new(format!("cannot compress the bundle: {e}"));
    let mut encoder = zstd::stream::write::Encoder::new(anonymous_file(temp)?, COMPRESSION_LEVEL)
        .map_err(fail)?;
    let workers = std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get);
    encoder
        .multithread(u32::try_from(workers).unwrap_or(1))
        .map_err(fail)?;
    Ok(encoder)
}

fn add_public_archives<W: Write>(builder: &mut Builder<W>, stage: &Path) -> Result<(), CiError> {
    let fail = |e: io::Error| CiError::new(format!("cannot list the public crate archives: {e}"));
    let list = public_archives::list(&stage.join("registry/cache")).map_err(fail)?;
    let mut header = tar::Header::new_gnu();
    header.set_size(u64::try_from(list.len()).unwrap_or(u64::MAX));
    header.set_mode(0o644);
    builder
        .append_data(&mut header, PUBLIC_ARCHIVES, list.as_bytes())
        .map_err(fail)
}

fn add_stage<W: Write>(builder: &mut Builder<W>, stage: &Path) -> Result<(), CiError> {
    match fs::symlink_metadata(stage) {
        Ok(meta) if meta.is_dir() => {}
        Ok(_) => {
            return Err(CiError::new(format!(
                "{} is a symbolic link or not a directory",
                stage.display()
            )));
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => {
            return Err(CiError::new(format!(
                "cannot read {}: {e}",
                stage.display()
            )));
        }
    }
    for tree in CARGO_TREES {
        let directory = stage.join(tree);
        match fs::symlink_metadata(&directory) {
            Ok(meta) if meta.is_dir() => {
                let public = REGISTRY_TREES.contains(&tree);
                if public {
                    builder
                        .append_dir(tree, &directory)
                        .map_err(|e| CiError::new(format!("cannot bundle {tree}: {e}")))?;
                }
                add_tree(builder, &directory, tree, public)?;
            }
            Ok(_) => {
                return Err(CiError::new(format!(
                    "{} is a symbolic link or not a directory",
                    directory.display()
                )));
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => {
                return Err(CiError::new(format!(
                    "cannot read {}: {e}",
                    directory.display()
                )));
            }
        }
    }
    Ok(())
}

fn add_tree<W: Write>(
    builder: &mut Builder<W>,
    directory: &Path,
    name: &str,
    omit_public: bool,
) -> Result<(), CiError> {
    let fail = |path: &Path, e: &dyn std::fmt::Display| {
        CiError::new(format!("cannot bundle {}: {e}", path.display()))
    };
    let mut entries: Vec<_> = fs::read_dir(directory)
        .and_then(Iterator::collect)
        .map_err(|e| fail(directory, &e))?;
    entries.sort_by_key(fs::DirEntry::file_name);
    for entry in entries {
        let path = entry.path();
        let file_name = entry.file_name();
        let part = file_name
            .to_str()
            .ok_or_else(|| fail(&path, &"the name is not UTF-8"))?;
        if omit_public && public_registry(part) {
            continue;
        }
        let child = format!("{name}/{part}");
        let meta = fs::symlink_metadata(&path).map_err(|e| fail(&path, &e))?;
        if meta.is_dir() {
            builder
                .append_dir(&child, &path)
                .map_err(|e| fail(&path, &e))?;
            add_tree(builder, &path, &child, false)?;
        } else if meta.is_file() {
            builder
                .append_path_with_name(&path, &child)
                .map_err(|e| fail(&path, &e))?;
        } else {
            return Err(fail(
                &path,
                &"it is a symbolic link or another entry that is not a regular file or directory",
            ));
        }
    }
    Ok(())
}

pub(super) fn staged_path(staging: &Path, target: &Target, assets: &[&str]) -> PathBuf {
    match target {
        Target::Cargo(parts) => parts
            .iter()
            .fold(staging.to_path_buf(), |path, part| path.join(part)),
        Target::Asset(index) => staging
            .join("assets")
            .join(index.to_string())
            .join(assets.get(*index).copied().unwrap_or_default()),
    }
}

pub(super) fn extract(
    reader: &mut impl Read,
    staging: &Path,
    assets: &[&str],
) -> Result<(), CiError> {
    let damaged =
        |e: &dyn std::fmt::Display| CiError::new(format!("the sealed bundle is damaged: {e}"));
    let mut decoder = zstd::stream::read::Decoder::new(reader).map_err(|e| damaged(&e))?;
    let mut archive = Archive::new(&mut decoder);
    let (mut bytes, mut count) = (0_u64, 0_u64);
    for entry in archive.entries().map_err(|e| damaged(&e))? {
        let mut entry = entry.map_err(|e| damaged(&e))?;
        count += 1;
        bytes = bytes.saturating_add(entry.size());
        if count > MAX_ENTRIES || bytes > MAX_BYTES {
            return Err(CiError::new(
                "the sealed bundle is larger than the extraction limit",
            ));
        }
        let kind = match entry.header().entry_type() {
            EntryType::Regular | EntryType::Continuous => EntryKind::File {
                executable: entry.header().mode().is_ok_and(|mode| mode & 0o111 != 0),
            },
            EntryType::Directory => EntryKind::Directory,
            _ => EntryKind::Other,
        };
        let name = entry.path_bytes().into_owned();
        let target = classify(&name, kind, assets)
            .map_err(|refusal| CiError::new(format!("the sealed bundle holds {refusal}")))?;
        let destination = staged_path(staging, &target, assets);
        place(&mut entry, kind, &destination).map_err(|e| damaged(&e))?;
    }
    io::copy(&mut decoder.take(MAX_BYTES), &mut io::sink()).map_err(|e| damaged(&e))?;
    Ok(())
}

fn place(entry: &mut impl Read, kind: EntryKind, destination: &Path) -> io::Result<()> {
    match kind {
        EntryKind::File { executable } => {
            if let Some(parent) = destination.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(if executable { 0o755 } else { 0o644 })
                .open(destination)?;
            io::copy(entry, &mut file).map(drop)
        }
        _ => fs::create_dir_all(destination),
    }
}
