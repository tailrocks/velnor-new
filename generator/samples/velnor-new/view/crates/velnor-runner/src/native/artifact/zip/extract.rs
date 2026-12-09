// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
// SPDX-FileContributor: tailrocks/velnor-legacy@1b9fc0388925d21ff44ba1be5027684c38c8e4c9 crates/velnor-runner/src/protocol.rs

use std::collections::VecDeque;
use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io::Read;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::AtomicBool;

use anyhow::{Context, Result, bail};
use rustix::fs::{
    AtFlags, FileType, Mode, OFlags, fchmod, mkdirat, openat, readlinkat, statat, unlinkat,
};
use rustix::io::Errno;
use zip::ZipArchive;
use zip::read::Config;
use zip::unstable::read::ZipIterable;

use super::{MAX_EXTRACTED_BYTES, MAX_MEMBERS, copy};

#[cfg(test)]
mod tests;

const MAX_LINK_HOPS: usize = 40;
const MAX_COMPONENTS: usize = 128;

#[cfg(target_os = "linux")]
const HANDLE: OFlags = OFlags::PATH;
#[cfg(target_os = "macos")]
const HANDLE: OFlags = OFlags::from_bits_retain(libc::O_SEARCH as u32);
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
const HANDLE: OFlags = OFlags::RDONLY;

const DIRECTORY: OFlags = HANDLE
    .union(OFlags::DIRECTORY)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::CLOEXEC);

#[cfg(test)]
type EnterHook = Box<dyn FnMut(&Path)>;

#[cfg(test)]
thread_local! {
    static AFTER_ENTER: std::cell::RefCell<Option<EnterHook>> =
        const { std::cell::RefCell::new(None) };
}

struct Root {
    handle: OwnedFd,
    path: PathBuf,
}

enum Step {
    Root,
    Enter(OsString),
    Up,
}

fn leaves(relative: &Path) -> anyhow::Error {
    anyhow::anyhow!(
        "artifact entry '{}' leads through a symbolic link outside the destination directory",
        relative.display()
    )
}

fn too_deep(relative: &Path) -> anyhow::Error {
    anyhow::anyhow!(
        "artifact entry '{}' is nested deeper than {MAX_COMPONENTS} path components",
        relative.display()
    )
}

fn check_depth(relative: &Path) -> Result<()> {
    if relative.components().count() > MAX_COMPONENTS {
        return Err(too_deep(relative));
    }
    Ok(())
}

fn open_root(destination: &Path) -> Result<Root> {
    fs::create_dir_all(destination).with_context(|| format!("create {}", destination.display()))?;
    let path = fs::canonicalize(destination)
        .with_context(|| format!("resolve {}", destination.display()))?;
    let handle = rustix::fs::open(&path, DIRECTORY, Mode::empty())
        .with_context(|| format!("open {}", path.display()))?;
    Ok(Root { handle, path })
}

fn steps_of(path: &Path, relative: &Path) -> Result<Vec<Step>> {
    path.components()
        .filter_map(|part| match part {
            Component::Normal(name) => Some(Ok(Step::Enter(name.to_owned()))),
            Component::ParentDir => Some(Ok(Step::Up)),
            Component::CurDir => None,
            Component::RootDir | Component::Prefix(_) => Some(Err(leaves(relative))),
        })
        .collect()
}

fn link_steps(root: &Root, target: &[u8], relative: &Path) -> Result<Vec<Step>> {
    let target = Path::new(OsStr::from_bytes(target));
    if target.is_absolute() {
        let inside = target
            .strip_prefix(&root.path)
            .map_err(|_| leaves(relative))?;
        let mut steps = vec![Step::Root];
        steps.extend(steps_of(inside, relative)?);
        return Ok(steps);
    }
    steps_of(target, relative)
}

fn ensure_dir(root: &Root, relative: &Path) -> Result<OwnedFd> {
    let mut current = root
        .handle
        .try_clone()
        .context("duplicate the destination handle")?;
    let mut ancestors: Vec<OwnedFd> = Vec::new();
    let mut walked = PathBuf::new();
    let mut pending: VecDeque<Step> = steps_of(relative, relative)?.into();
    let mut hops = 0_usize;
    while let Some(step) = pending.pop_front() {
        let name = match step {
            Step::Root => {
                current = root
                    .handle
                    .try_clone()
                    .context("duplicate the destination handle")?;
                ancestors.clear();
                walked = PathBuf::new();
                continue;
            }
            Step::Up => {
                current = ancestors.pop().ok_or_else(|| leaves(relative))?;
                walked.pop();
                continue;
            }
            Step::Enter(name) => name,
        };
        if ancestors.len() >= MAX_COMPONENTS {
            return Err(too_deep(relative));
        }
        let here = walked.join(&name);
        match mkdirat(&current, name.as_os_str(), Mode::from_raw_mode(0o777)) {
            Ok(()) | Err(Errno::EXIST) => {}
            Err(error) => return Err(error).with_context(|| format!("create {}", here.display())),
        }
        match openat(&current, name.as_os_str(), DIRECTORY, Mode::empty()) {
            Ok(next) => {
                ancestors.push(std::mem::replace(&mut current, next));
                walked = here;
                #[cfg(test)]
                AFTER_ENTER.with_borrow_mut(|hook| {
                    if let Some(hook) = hook {
                        hook(&walked);
                    }
                });
            }
            Err(Errno::LOOP | Errno::NOTDIR) => {
                let target = match readlinkat(&current, name.as_os_str(), Vec::new()) {
                    Ok(target) => target,
                    Err(Errno::INVAL) => bail!(
                        "artifact entry '{}' is declared as a directory but '{}' is not a directory",
                        relative.display(),
                        here.display()
                    ),
                    Err(error) => {
                        return Err(error).with_context(|| format!("read {}", here.display()));
                    }
                };
                hops += 1;
                if hops > MAX_LINK_HOPS {
                    bail!(
                        "artifact entry '{}' leads through too many symbolic links",
                        relative.display()
                    );
                }
                for step in link_steps(root, target.to_bytes(), relative)?
                    .into_iter()
                    .rev()
                {
                    pending.push_front(step);
                }
            }
            Err(error) => return Err(error).with_context(|| format!("open {}", here.display())),
        }
    }
    Ok(current)
}

fn create_fresh(directory: &OwnedFd, name: &OsStr) -> Result<File> {
    let kept = statat(directory, name, AtFlags::SYMLINK_NOFOLLOW)
        .ok()
        .filter(|stat| FileType::from_raw_mode(stat.st_mode) == FileType::RegularFile)
        .map(|stat| Mode::from_raw_mode(stat.st_mode & 0o777));
    if kept.is_some_and(|mode| mode.bits() & 0o200 == 0) {
        bail!("refusing to replace a read-only file");
    }
    match unlinkat(directory, name, AtFlags::empty()) {
        Ok(()) | Err(Errno::NOENT) => {}
        Err(error) => return Err(error).context("replace the existing path"),
    }
    let created = openat(
        directory,
        name,
        OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::from_raw_mode(0o666),
    )?;
    if let Some(mode) = kept {
        fchmod(&created, mode).context("keep the mode of the replaced file")?;
    }
    Ok(File::from(created))
}

fn create_member(root: &Root, relative: &Path) -> Result<File> {
    let (Some(name), Some(parent)) = (relative.file_name(), relative.parent()) else {
        bail!("artifact entry '{}' has no file name", relative.display());
    };
    let directory = ensure_dir(root, parent)?;
    create_fresh(&directory, name).with_context(|| format!("create {}", relative.display()))
}

fn check_member_count(file: &File) -> Result<()> {
    let records =
        ZipIterable::try_new(file, Config::default()).context("read the downloaded zip")?;
    if records.len() > MAX_MEMBERS {
        bail!("artifact contains more than {MAX_MEMBERS} files");
    }
    Ok(())
}

pub(in super::super) fn install(
    archive: &Path,
    destination: &Path,
    raw_name: Option<&str>,
    stop: &AtomicBool,
) -> Result<()> {
    match raw_name {
        Some(name) => store(archive, destination, name, stop),
        None => extract(archive, destination, stop),
    }
}

fn store(archive: &Path, destination: &Path, name: &str, stop: &AtomicBool) -> Result<()> {
    check_depth(Path::new(name))?;
    let root = open_root(destination)?;
    let mut input = File::open(archive).context("open the downloaded file")?;
    let mut output = create_member(&root, Path::new(name))?;
    copy(&mut input, &mut output, stop).with_context(|| format!("write {name}"))?;
    Ok(())
}

fn extract(archive: &Path, destination: &Path, stop: &AtomicBool) -> Result<()> {
    #[cfg(feature = "test-support")]
    crate::expr::Seam::hold_before_open(archive);
    let file = File::open(archive).context("open the downloaded zip")?;
    check_member_count(&file)?;
    let mut zip = ZipArchive::new(file).context("read the downloaded zip")?;
    let mut total = 0_u64;
    for index in 0..zip.len() {
        let member = zip.by_index(index).context("read a zip entry")?;
        if member.enclosed_name().is_none() {
            bail!(
                "artifact entry '{}' is outside the destination directory",
                String::from_utf8_lossy(member.name_raw())
            );
        }
        if member.is_symlink() {
            bail!(
                "artifact entry '{}' is a symbolic link",
                String::from_utf8_lossy(member.name_raw())
            );
        }
        total = total.saturating_add(member.size());
        if total > MAX_EXTRACTED_BYTES {
            bail!("artifact is larger than the {MAX_EXTRACTED_BYTES}-byte extraction limit");
        }
    }
    let root = open_root(destination)?;
    let mut remaining = MAX_EXTRACTED_BYTES;
    for index in 0..zip.len() {
        let mut member = zip.by_index(index).context("read a zip entry")?;
        let Some(relative) = member.enclosed_name() else {
            bail!(
                "artifact entry '{}' is outside the destination directory",
                String::from_utf8_lossy(member.name_raw())
            );
        };
        check_depth(&relative)?;
        if member.is_dir() {
            ensure_dir(&root, &relative)?;
            continue;
        }
        if relative.file_name().is_none() || relative.parent().is_none() {
            continue;
        }
        let mut output = create_member(&root, &relative)?;
        let copied = copy(&mut (&mut member).take(remaining + 1), &mut output, stop)
            .with_context(|| format!("extract {}", relative.display()))?;
        if copied > remaining {
            bail!("artifact is larger than the {MAX_EXTRACTED_BYTES}-byte extraction limit");
        }
        remaining -= copied;
    }
    Ok(())
}
