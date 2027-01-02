// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::ffi::OsStr;
use std::fs::File;
use std::io::{PipeReader, PipeWriter, Read as _, Write as _};
use std::os::fd::{AsFd, OwnedFd};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result, bail, ensure};
use rustix::fs::{
    AtFlags, Mode, OFlags, RawMode, fchmod, fstat, mkdirat, openat, renameat, unlinkat,
};
use rustix::io::Errno;
use rustix::process::geteuid;
use sha2::{Digest, Sha256};
use tokio::task::JoinHandle;

use super::cache::DATA;
use super::incoming::Upload;
use super::layout::{Layout, SHARED, TRAVERSABLE};
use super::proto::Response;
use super::safe_fs::{directory_flags, open_path, open_regular};

mod archive;

pub(crate) const MAX_TOOL_BYTES: u64 = 256 * 1024 * 1024;
const CHUNK: usize = 1 << 20;
const READY: &str = ".ready";
const ARCHIVE: &str = "archive.sha256";
const BINARY: &str = "velnor-ci";
const TOOLS: &str = "tools";
const TOOLS_DIR: &str = "velnor-ci";

fn failed(error: impl std::fmt::Display) -> Response {
    Response::Failed {
        message: format!("{error:#}"),
    }
}

fn valid_digest(digest: &str) -> bool {
    digest.len() == 64
        && digest
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

struct Intake {
    bytes: u64,
}

fn pump(reader: &PipeReader, mut data: File, abort: &AtomicBool) -> Result<Intake> {
    let mut buffer = vec![0_u8; CHUNK];
    let mut total = 0_u64;
    loop {
        if abort.load(Ordering::Relaxed) {
            bail!("the tool upload was aborted");
        }
        match (&*reader).read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => {
                total += u64::try_from(count)?;
                ensure!(
                    total <= MAX_TOOL_BYTES,
                    "the tool upload exceeds the {MAX_TOOL_BYTES} byte limit"
                );
                data.write_all(&buffer[..count])?;
            }
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(Intake { bytes: total })
}

struct AbortOnDrop(Arc<AtomicBool>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

pub(crate) struct ToolSession {
    layout: Layout,
    digest: String,
    content: String,
    upload: Arc<Upload>,
    abort: Arc<AtomicBool>,
    intake: Option<JoinHandle<Result<Intake>>>,
    armed: bool,
}

pub(crate) fn existing(layout: &Layout, digest: &str) -> bool {
    layout
        .root
        .join(TOOLS)
        .join(TOOLS_DIR)
        .join(digest)
        .join(READY)
        .is_file()
}

pub(super) fn begin(
    layout: &Layout,
    digest: String,
    content: String,
) -> Result<(ToolSession, PipeWriter), Response> {
    if !valid_digest(&digest) {
        return Err(failed(
            "the tool digest must be a lowercase sha256 hex digest",
        ));
    }
    if !valid_digest(&content) {
        return Err(failed(
            "the tool content digest must be a lowercase sha256 hex digest",
        ));
    }
    if existing(layout, &digest) {
        return Err(Response::AlreadyExists);
    }
    let (reader, writer) = std::io::pipe().map_err(failed)?;
    let name = layout.next_name();
    let (upload, data) = layout.create_incoming(&name).map_err(failed)?;
    let abort = Arc::new(AtomicBool::new(false));
    let intake = {
        let abort = Arc::clone(&abort);
        tokio::task::spawn_blocking(move || pump(&reader, data, &abort))
    };
    let session = ToolSession {
        layout: layout.clone(),
        digest,
        content,
        upload,
        abort,
        intake: Some(intake),
        armed: true,
    };
    Ok((session, writer))
}

fn open_tool_dir(parent: &OwnedFd, name: &str, mode: RawMode) -> Result<OwnedFd> {
    match mkdirat(parent, name, Mode::from_bits_truncate(mode)) {
        Ok(()) | Err(Errno::EXIST) => {}
        Err(error) => return Err(error).with_context(|| format!("create {name}")),
    }
    let dir = openat(parent, name, directory_flags(), Mode::empty())
        .with_context(|| format!("open {name}"))?;
    let stats = fstat(&dir).with_context(|| format!("stat {name}"))?;
    ensure!(
        stats.st_uid == geteuid().as_raw(),
        "{name} is not owned by this broker"
    );
    ensure!(
        stats.st_mode & 0o022 == 0,
        "{name} is writable by group or others"
    );
    fchmod(&dir, Mode::from_bits_truncate(mode)).with_context(|| format!("mode of {name}"))?;
    Ok(dir)
}

fn open_tools_store(root: &Path) -> Result<OwnedFd> {
    let base = open_path(root).context("open the store root")?;
    let tools = open_tool_dir(&base, TOOLS, SHARED)?;
    open_tool_dir(&tools, TOOLS_DIR, TRAVERSABLE)
}

fn set_mode(dir: &OwnedFd, name: &str, mode: RawMode) -> Result<()> {
    let fd = openat(
        dir,
        name,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .with_context(|| format!("open {name}"))?;
    fchmod(&fd, Mode::from_bits_truncate(mode)).with_context(|| format!("mode of {name}"))
}

fn write_marker(dir: &OwnedFd, name: &str, contents: &[u8]) -> Result<()> {
    let fd = openat(
        dir,
        name,
        OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::from_bits_truncate(0o444),
    )
    .with_context(|| format!("create {name}"))?;
    let mut file = File::from(fd);
    file.write_all(contents)
        .with_context(|| format!("write {name}"))?;
    file.flush().with_context(|| format!("write {name}"))?;
    drop(file);
    set_mode(dir, name, 0o444)
}

fn sha256_of(dir: &OwnedFd) -> Result<String> {
    let mut file = open_regular(dir.as_fd(), DATA).context("open the staged tool")?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; CHUNK];
    loop {
        let read = file.read(&mut buffer).context("read the staged tool")?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    let digest = hasher.finalize();
    Ok(crate::expr::hex_digest(&digest))
}

fn publish(
    layout: &Layout,
    digest: &str,
    content: &str,
    upload: &Upload,
    abort: &AtomicBool,
) -> Result<Response> {
    let actual_archive = sha256_of(&upload.dir)?;
    ensure!(
        actual_archive == digest,
        "the uploaded archive has sha256 {actual_archive}, not the declared {digest}"
    );
    let derived = archive::extract(&upload.dir, MAX_TOOL_BYTES, &actual_archive, abort)?;
    ensure!(
        derived == content,
        "the uploaded archive holds velnor-ci with sha256 {derived}, not the declared {content}"
    );
    renameat(&upload.dir, archive::TEMP, &upload.dir, BINARY).context("name the staged tool")?;
    unlinkat(&upload.dir, DATA, AtFlags::empty()).context("remove the staged archive")?;
    set_mode(&upload.dir, BINARY, 0o555)?;
    write_marker(&upload.dir, ARCHIVE, format!("{digest}\n").as_bytes())?;
    write_marker(&upload.dir, READY, derived.as_bytes())?;
    let store = open_tools_store(&layout.root)?;
    match openat(&store, digest, directory_flags(), Mode::empty()) {
        Ok(_) => return Ok(Response::AlreadyExists),
        Err(Errno::NOENT) => {}
        Err(error) => return Err(error).with_context(|| format!("inspect tool {digest}")),
    }
    match upload.rename_into(store.as_fd(), OsStr::new(digest)) {
        Ok(()) => Ok(Response::Published {
            scope: format!("{TOOLS}/{TOOLS_DIR}/{digest}"),
        }),
        Err(Errno::EXIST | Errno::NOTEMPTY) => Ok(Response::AlreadyExists),
        Err(error) => Err(error).with_context(|| format!("publish tool {digest}")),
    }
}

impl ToolSession {
    async fn intake(&mut self) -> Result<Intake> {
        let Some(handle) = self.intake.take() else {
            bail!("the tool upload was already closed");
        };
        handle.await?
    }

    pub(super) async fn abort(mut self) -> Response {
        self.abort.store(true, Ordering::Relaxed);
        let _ = self.intake().await;
        self.armed = false;
        self.upload.discard();
        Response::Done {
            notices: Vec::new(),
        }
    }

    pub(super) async fn seal(mut self, bytes: u64) -> Response {
        match self.intake().await {
            Ok(intake) if intake.bytes == bytes => {}
            Ok(intake) => {
                self.armed = false;
                self.upload.discard();
                return failed(format!(
                    "the tool stream held {} bytes, not the {bytes} the sender sealed",
                    intake.bytes
                ));
            }
            Err(error) => {
                self.armed = false;
                self.upload.discard();
                return failed(error);
            }
        }
        self.armed = false;
        let (layout, digest, content, upload) = (
            self.layout.clone(),
            self.digest.clone(),
            self.content.clone(),
            Arc::clone(&self.upload),
        );
        let upload_copy = Arc::clone(&self.upload);
        let abort_copy = Arc::clone(&self.abort);
        let _guard = AbortOnDrop(Arc::clone(&self.abort));
        let published = tokio::task::spawn_blocking(move || {
            publish(&layout, &digest, &content, &upload_copy, &abort_copy)
        })
        .await
        .unwrap_or_else(|error| Err(anyhow::anyhow!("tool publish task failed: {error}")));
        if published.is_err() {
            upload.discard();
        }
        match published {
            Ok(response) => response,
            Err(error) => failed(error),
        }
    }
}

impl Drop for ToolSession {
    fn drop(&mut self) {
        if self.armed {
            self.abort.store(true, Ordering::Relaxed);
            self.upload.discard();
        }
    }
}
