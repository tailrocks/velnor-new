// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::ffi::OsStr;
use std::io::{Read as _, Write as _};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::path::Component;

use anyhow::{Context, Result, bail, ensure};
use rustix::fs::{Mode, OFlags, RawMode, fchmod, fstat, mkdirat, openat, renameat};
use rustix::io::Errno;
use rustix::process::geteuid;

use super::facts::TrustedFacts;
use super::layout::{Layout, SHARED};
use super::proto::{Denied, Response};
use super::publish::sync_fd;
use super::safe_fs::{directory_flags, open_path, open_regular, purge};
use super::tools_index::{self, INDEX_DIR, NAME, READY, Record};

const TOOLS: &str = "tools";
const FILE_MODE: RawMode = 0o444;
const INDEX_SIZE: usize = 16 * 1024 * 1024;

fn failed(message: impl std::fmt::Display) -> Response {
    Response::Failed {
        message: format!("{message:#}"),
    }
}

fn confined(entry: &str, prefix: &str) -> bool {
    let Some(relative) = entry.strip_prefix(prefix) else {
        return false;
    };
    !relative.is_empty()
        && !entry.contains(['\0', '\n', '\r', ':'])
        && std::path::Path::new(relative)
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
}

fn valid_paths(record: &Record, prefix: &str) -> bool {
    record.bin_dirs.iter().all(|entry| confined(entry, prefix))
        && record
            .mbx_cargo_shim_target
            .as_deref()
            .is_none_or(|entry| confined(entry, prefix))
}

fn valid_env_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes
        .next()
        .is_some_and(|byte| byte.is_ascii_alphabetic() || byte == b'_')
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

fn bare_toolchain(value: &str) -> bool {
    value.starts_with(|first: char| first.is_ascii_alphanumeric())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_'))
}

fn valid_version_text(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 256
        && !text
            .chars()
            .any(|character| character.is_control() || character == '\0')
}

fn valid_tool_versions(record: &Record) -> bool {
    record
        .tool_versions
        .iter()
        .all(|(name, value)| valid_env_name(name) && valid_version_text(value))
}

fn allowed_roots(
    tools: &std::path::Path,
    store_key: &str,
    mise_version: &str,
) -> Vec<std::path::PathBuf> {
    let store = tools.join(store_key);
    vec![
        store.join("data"),
        store.join("cargo"),
        store.join("rustup"),
        tools.join("mise").join(mise_version),
    ]
}

fn valid_resolved_path(
    entry: &str,
    tools: &std::path::Path,
    store_key: &str,
    mise_version: &str,
    want_dir: bool,
) -> bool {
    let prefix = format!("{}/", tools.display());
    if !confined(entry, &prefix) {
        return false;
    }
    let Ok(real) = std::fs::canonicalize(entry) else {
        return false;
    };
    let roots = allowed_roots(tools, store_key, mise_version);
    if !roots
        .iter()
        .any(|root| std::fs::canonicalize(root).is_ok_and(|resolved| real.starts_with(resolved)))
    {
        return false;
    }
    let meta = std::fs::metadata(&real);
    if want_dir {
        meta.is_ok_and(|meta| meta.is_dir())
    } else {
        use std::os::unix::fs::PermissionsExt as _;
        meta.is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
    }
}

fn valid_record(record: &Record, tools: &std::path::Path, mise_version: &str) -> bool {
    let store = tools.join(&record.store_key);
    let rustup = store.join("rustup");
    if !record
        .bin_dirs
        .iter()
        .all(|entry| valid_resolved_path(entry, tools, &record.store_key, mise_version, true))
    {
        return false;
    }
    if let Some(target) = &record.mbx_cargo_shim_target
        && !valid_resolved_path(target, tools, &record.store_key, mise_version, false)
    {
        return false;
    }
    if !valid_tool_versions(record) {
        return false;
    }
    record.env_exports.iter().all(|(name, value)| {
        if name == "RUSTUP_HOME" {
            let given = std::path::Path::new(value);
            given == rustup
                || (std::fs::canonicalize(given).is_ok()
                    && std::fs::canonicalize(given).ok() == std::fs::canonicalize(&rustup).ok())
        } else if name == "RUSTUP_TOOLCHAIN" {
            bare_toolchain(value)
        } else {
            false
        }
    })
}

fn open_directory(parent: BorrowedFd<'_>, name: &str, mode: RawMode) -> Result<OwnedFd> {
    let created = match mkdirat(parent, name, Mode::from_bits_truncate(mode)) {
        Ok(()) => true,
        Err(Errno::EXIST) => false,
        Err(error) => return Err(error).with_context(|| format!("create {name}")),
    };
    let directory = openat(parent, name, directory_flags(), Mode::empty())
        .with_context(|| format!("open {name}"))?;
    let stats = fstat(&directory).with_context(|| format!("stat {name}"))?;
    ensure!(
        stats.st_uid == geteuid().as_raw(),
        "{name} is not owned by this broker"
    );
    ensure!(
        stats.st_mode & 0o022 == 0,
        "{name} is writable by group or others"
    );
    if created {
        fchmod(&directory, Mode::from_bits_truncate(mode))
            .with_context(|| format!("mode of {name}"))?;
    }
    Ok(directory)
}

fn read_bounded(directory: BorrowedFd<'_>, name: &str, limit: usize) -> Result<Vec<u8>> {
    let file = open_regular(directory, name).with_context(|| format!("open {name}"))?;
    let mut bytes = Vec::new();
    file.take(u64::try_from(limit).unwrap_or(u64::MAX) + 1)
        .read_to_end(&mut bytes)
        .with_context(|| format!("read {name}"))?;
    ensure!(bytes.len() <= limit, "{name} is too large");
    Ok(bytes)
}

fn existing_valid(
    owner: BorrowedFd<'_>,
    tools_key: &str,
    store_key: &str,
    activation_digest: &str,
) -> bool {
    let Ok(directory) = openat(owner, tools_key, directory_flags(), Mode::empty()) else {
        return false;
    };
    let Ok(bytes) = read_bounded(directory.as_fd(), NAME, INDEX_SIZE) else {
        return false;
    };
    let Some((record, digest)) = tools_index::decode(&bytes) else {
        return false;
    };
    if record.store_key != store_key || record.activation_digest != activation_digest {
        return false;
    }
    let Ok(marker) = read_bounded(directory.as_fd(), READY, 1024) else {
        return false;
    };
    String::from_utf8_lossy(&marker).trim() == digest
}

fn write_file(directory: BorrowedFd<'_>, name: &str, bytes: &[u8]) -> Result<()> {
    let descriptor = openat(
        directory,
        name,
        OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::from_bits_truncate(0o600),
    )
    .with_context(|| format!("create {name}"))?;
    let mut file = std::fs::File::from(descriptor);
    file.write_all(bytes)
        .with_context(|| format!("write {name}"))?;
    file.sync_all().with_context(|| format!("sync {name}"))?;
    drop(file);
    let opened = openat(
        directory,
        name,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .with_context(|| format!("open {name}"))?;
    fchmod(&opened, Mode::from_bits_truncate(FILE_MODE)).with_context(|| format!("mode of {name}"))
}

fn stage(owner: BorrowedFd<'_>, staging: &str, bytes: &[u8], marker: &[u8]) -> Result<OwnedFd> {
    mkdirat(owner, staging, Mode::from_bits_truncate(0o700)).context("create the index staging")?;
    let directory = openat(owner, staging, directory_flags(), Mode::empty())
        .context("open the index staging")?;
    write_file(directory.as_fd(), NAME, bytes)?;
    write_file(directory.as_fd(), READY, marker)?;
    fchmod(&directory, Mode::from_bits_truncate(SHARED)).context("mode of the index staging")?;
    sync_fd(&directory, "the tools index staging")?;
    Ok(directory)
}

fn publish_now(
    root: &std::path::Path,
    owner_hash: &str,
    tools_key: &str,
    store_key: &str,
    activation_digest: &str,
    bytes: &[u8],
    marker: &[u8],
) -> Result<Response> {
    let base = open_path(root).context("open the store root")?;
    let tools = open_directory(base.as_fd(), TOOLS, SHARED)?;
    let indexes = open_directory(tools.as_fd(), INDEX_DIR, SHARED)?;
    let owner = open_directory(indexes.as_fd(), owner_hash, SHARED)?;
    match openat(owner.as_fd(), tools_key, directory_flags(), Mode::empty()) {
        Ok(directory) => {
            drop(directory);
            if existing_valid(owner.as_fd(), tools_key, store_key, activation_digest) {
                return Ok(Response::AlreadyExists);
            }
            purge(owner.as_fd(), OsStr::new(tools_key))
                .context("remove the invalid tools index")?;
        }
        Err(Errno::NOENT) => {}
        Err(error) => return Err(error).with_context(|| format!("inspect {tools_key}")),
    }
    let staging = format!(".index-{}", uuid::Uuid::new_v4().simple());
    let staged = stage(owner.as_fd(), &staging, bytes, marker);
    if let Err(error) = staged {
        let _ = purge(owner.as_fd(), OsStr::new(&staging));
        return Err(error);
    }
    match renameat(owner.as_fd(), staging.as_str(), owner.as_fd(), tools_key) {
        Ok(()) => Ok(Response::Published {
            scope: format!("{TOOLS}/{INDEX_DIR}/{owner_hash}/{tools_key}"),
        }),
        Err(Errno::EXIST | Errno::NOTEMPTY) => {
            let _ = purge(owner.as_fd(), OsStr::new(&staging));
            if existing_valid(owner.as_fd(), tools_key, store_key, activation_digest) {
                Ok(Response::AlreadyExists)
            } else {
                bail!("the tools index {tools_key} could not be published")
            }
        }
        Err(error) => {
            let _ = purge(owner.as_fd(), OsStr::new(&staging));
            Err(error).with_context(|| format!("publish tools index {tools_key}"))
        }
    }
}

pub(super) async fn publish(
    layout: &Layout,
    facts: &TrustedFacts,
    mise_version: &str,
    tools_key: String,
    record: Record,
) -> Response {
    if facts.is_fork_pull_request() {
        return Response::Denied(Denied::ForkPullRequest);
    }
    if !facts.may_publish_shared_tools() {
        return Response::Denied(Denied::ReadOnlyEvent);
    }
    if !tools_index::valid_key(&tools_key)
        || !tools_index::valid_key(&record.store_key)
        || !tools_index::valid_key(&record.activation_digest)
    {
        return failed("the tools index key is not a blake3 hex digest");
    }
    if tools_index::derive_tools_key(&record.store_key, &record.activation_digest) != tools_key {
        return failed("the tools index key does not match its store key and activation digest");
    }
    let (expected_store, expected_activation) =
        match crate::native::trusted_tools_identity(&layout.root, facts, mise_version) {
            Ok(expected) => expected,
            Err(error) => return failed(format!("the tools index cannot be derived: {error}")),
        };
    if record.store_key != expected_store || record.activation_digest != expected_activation {
        return failed("the tools index does not match the trusted commit");
    }
    let tools =
        std::fs::canonicalize(layout.root.join(TOOLS)).unwrap_or_else(|_| layout.root.join(TOOLS));
    let prefix = format!("{}/", tools.display());
    if !valid_paths(&record, &prefix) || !valid_record(&record, &tools, mise_version) {
        return failed("the tools index names a path outside the read-only tools store");
    }
    let Some(bytes) = record.encode() else {
        return failed("the tools index entries exceed their limits");
    };
    if bytes.len() > INDEX_SIZE {
        return failed("the tools index is too large");
    }
    let Some(digest) = tools_index::digest_hex(&bytes) else {
        return failed("the tools index digest could not be computed");
    };
    let marker = format!("{digest}\n").into_bytes();
    let root = layout.root.clone();
    let owner = crate::broker::cache::cache_owner_hash(facts);
    let record_store = record.store_key;
    let record_activation = record.activation_digest;
    let published = tokio::task::spawn_blocking(move || {
        publish_now(
            &root,
            &owner,
            &tools_key,
            &record_store,
            &record_activation,
            &bytes,
            &marker,
        )
    })
    .await;
    match published {
        Ok(Ok(response)) => response,
        Ok(Err(error)) => failed(error),
        Err(error) => failed(format!("the tools index publish task failed: {error}")),
    }
}

#[cfg(test)]
mod tests {
    use super::confined;

    #[test]
    fn confined_rejects_lexical_escapes() {
        assert!(confined("/store/tools/a/bin", "/store/tools/"));
        assert!(!confined("/store/tools/a/../../cache", "/store/tools/"));
        assert!(!confined("/store/tools/./bin", "/store/tools/"));
        assert!(!confined("/store/tools/", "/store/tools/"));
        assert!(!confined("/store/toolsx/bin", "/store/tools/"));
    }
}
