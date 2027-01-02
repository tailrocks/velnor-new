// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::io::Write as _;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use rustix::fs::{FlockOperation, Mode, OFlags, flock, open};
use velnor_cow::{CowEngine, CowPolicy, ReceiptV3};

use super::cache::{CacheOwner, owner_hash};
use super::facts::TrustedFacts;
use super::location::mirror_path;
use super::odb;
use super::odb::CheckoutSpec;

pub(crate) const SEEDS: &str = "git-seeds";
const PUBLIC: u32 = 0o755;
const JOBS: usize = 8;

pub(crate) fn owner_hash_for(facts: &TrustedFacts) -> String {
    owner_hash(&CacheOwner::of(facts))
}

pub(crate) fn owner_root(root: &Path, owner: &str) -> PathBuf {
    root.join(SEEDS).join(owner)
}

pub(crate) fn seed_dir(root: &Path, owner: &str, sha: &str, sparse: &str) -> PathBuf {
    owner_root(root, owner).join(sha).join(sparse)
}

fn receipt_path(dir: &Path) -> PathBuf {
    let Some(parent) = dir.parent() else {
        return dir.with_extension("vnr3");
    };
    let name = dir
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    parent.join(format!("{name}.vnr3"))
}

fn hex_component(value: &str, len: usize) -> bool {
    value.len() == len
        && value
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

pub(crate) fn valid_sha(sha: &str) -> bool {
    hex_component(sha, 40)
}

pub(crate) fn valid_sparse(sparse: &str) -> bool {
    hex_component(sparse, 64)
}

pub(crate) fn relative_path(path: &str) -> Option<PathBuf> {
    let path = Path::new(path);
    if path.is_absolute() {
        return None;
    }
    let mut relative = PathBuf::new();
    for component in path.components() {
        match component {
            std::path::Component::Normal(part) => relative.push(part),
            std::path::Component::CurDir => {}
            _ => return None,
        }
    }
    Some(relative)
}

pub(crate) fn key(sha: &str, depth: &str, sparse: &[String], cone: bool) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(sha.as_bytes());
    hasher.update(b"\0");
    hasher.update(depth.as_bytes());
    hasher.update(b"\0");
    hasher.update(if cone { b"cone" } else { b"flat" });
    for pattern in sparse {
        hasher.update(b"\0");
        hasher.update(pattern.as_bytes());
    }
    hasher.finalize().to_hex().to_string()
}

fn mirror_clean(mirror: &Path) -> bool {
    for name in ["sweep-needed", "shallow", "info/grafts"] {
        if std::fs::symlink_metadata(mirror.join(name)).is_ok() {
            return false;
        }
    }
    match std::fs::symlink_metadata(mirror.join("packed-refs")) {
        Ok(meta) => meta.is_file() && !meta.file_type().is_symlink(),
        Err(error) => error.kind() == std::io::ErrorKind::NotFound,
    }
}

fn regular_file(path: &Path) -> bool {
    std::fs::symlink_metadata(path)
        .is_ok_and(|meta| meta.is_file() && !meta.file_type().is_symlink())
}

fn valid_published(dir: &Path, sha: &str) -> bool {
    let Ok(receipt) = ReceiptV3::read(&receipt_path(dir)) else {
        return false;
    };
    if receipt.verify_tree(dir).is_err() {
        return false;
    }
    if !receipt
        .entries()
        .iter()
        .any(|entry| entry.path == b".git/HEAD")
    {
        return false;
    }
    let head = dir.join(".git/HEAD");
    regular_file(&head) && std::fs::read_to_string(&head).is_ok_and(|head| head.trim() == sha)
}

fn lock_directory(path: &Path) -> Option<rustix::fd::OwnedFd> {
    let directory = open(
        path,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .ok()?;
    flock(&directory, FlockOperation::LockExclusive).ok()?;
    Some(directory)
}

fn checkout_ok(
    mirror: &Path,
    facts: &TrustedFacts,
    sha: &str,
    directory: &Path,
    sparse: &[String],
    cone: bool,
) -> bool {
    let remote = facts.clone_url();
    let spec = CheckoutSpec {
        remote: &remote,
        sparse,
        cone,
    };
    odb::verify_checkout(mirror, sha, directory, &spec)
}

fn try_clone_now(
    root: &Path,
    facts: &TrustedFacts,
    sha: &str,
    sparse: &str,
    sparse_patterns: &[String],
    cone: bool,
    workspace: &Path,
) -> Option<()> {
    if facts.is_fork_pull_request() || !valid_sha(sha) || !valid_sparse(sparse) {
        return None;
    }
    let owner = owner_hash_for(facts);
    let dir = seed_dir(root, &owner, sha, sparse);
    let meta = std::fs::symlink_metadata(&dir).ok()?;
    if !meta.is_dir() || meta.file_type().is_symlink() {
        return None;
    }
    if !valid_published(&dir, sha) {
        return None;
    }
    let head_path = dir.join(".git/HEAD");
    if !regular_file(&head_path) {
        return None;
    }
    let head = std::fs::read_to_string(&head_path).ok()?;
    if head.trim() != sha {
        return None;
    }
    let mirror = mirror_path(root, facts).ok()?;
    if !mirror_clean(&mirror)
        || !odb::mirror_usable(&mirror)
        || !checkout_ok(&mirror, facts, sha, &dir, sparse_patterns, cone)
    {
        return None;
    }
    let reference = facts.git_ref();
    if reference.starts_with("refs/tags/") && !odb::verify_tag_ref(&mirror, &reference, sha) {
        return None;
    }
    let parent = workspace.parent()?;
    let staging = parent.join(format!(".seed-clone-{}", uuid::Uuid::new_v4().simple()));
    if CowEngine::clone_tree(&dir, &staging, CowPolicy::Fallback, JOBS).is_err() {
        let _ = std::fs::remove_dir_all(&staging);
        return None;
    }
    if std::fs::symlink_metadata(workspace).is_ok() && std::fs::remove_dir_all(workspace).is_err() {
        let _ = std::fs::remove_dir_all(&staging);
        return None;
    }
    if std::fs::rename(&staging, workspace).is_err() {
        let _ = std::fs::remove_dir_all(&staging);
        return None;
    }
    Some(())
}

pub(crate) async fn try_clone(
    root: &Path,
    facts: &TrustedFacts,
    sha: &str,
    sparse: &str,
    sparse_patterns: &[String],
    cone: bool,
    workspace: &Path,
) -> Option<()> {
    let root = root.to_path_buf();
    let facts = facts.clone();
    let sha = sha.to_owned();
    let sparse = sparse.to_owned();
    let sparse_patterns = sparse_patterns.to_vec();
    let workspace = workspace.to_path_buf();
    tokio::task::spawn_blocking(move || {
        try_clone_now(
            &root,
            &facts,
            &sha,
            &sparse,
            &sparse_patterns,
            cone,
            &workspace,
        )
    })
    .await
    .ok()
    .flatten()
}

fn create_directory(path: &Path) -> Option<()> {
    std::fs::create_dir_all(path).ok()?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(PUBLIC)).ok()?;
    Some(())
}

fn publish_now(
    root: &Path,
    facts: &TrustedFacts,
    sha: &str,
    sparse: &str,
    sparse_patterns: &[String],
    cone: bool,
    workspace: &Path,
) -> Option<()> {
    if facts.is_fork_pull_request()
        || !facts.may_write_stores()
        || !valid_sha(sha)
        || !valid_sparse(sparse)
    {
        return None;
    }
    let mirror = mirror_path(root, facts).ok()?;
    let owner = owner_hash_for(facts);
    let dir = seed_dir(root, &owner, sha, sparse);
    let parent = dir.parent()?;
    let seeds = root.join(SEEDS);
    create_directory(&seeds)?;
    create_directory(&owner_root(root, &owner))?;
    create_directory(parent)?;
    let _lock = lock_directory(parent)?;
    if let Ok(meta) = std::fs::symlink_metadata(&dir) {
        if meta.is_dir() && !meta.file_type().is_symlink() {
            if valid_published(&dir, sha)
                && mirror_clean(&mirror)
                && odb::mirror_usable(&mirror)
                && checkout_ok(&mirror, facts, sha, &dir, sparse_patterns, cone)
            {
                return Some(());
            }
            std::fs::remove_dir_all(&dir).ok()?;
            let _ = std::fs::remove_file(receipt_path(&dir));
        } else {
            return None;
        }
    }
    let serial = uuid::Uuid::new_v4().simple().to_string();
    let staging = parent.join(format!(".staging-{serial}"));
    if CowEngine::clone_tree(workspace, &staging, CowPolicy::Fallback, JOBS).is_err() {
        let _ = std::fs::remove_dir_all(&staging);
        return None;
    }
    if !mirror_clean(&mirror)
        || !odb::mirror_usable(&mirror)
        || !checkout_ok(&mirror, facts, sha, &staging, sparse_patterns, cone)
    {
        let _ = std::fs::remove_dir_all(&staging);
        return None;
    }
    let Ok(receipt) = ReceiptV3::of_tree(&staging) else {
        let _ = std::fs::remove_dir_all(&staging);
        return None;
    };
    let temp_receipt = parent.join(format!(".receipt-{serial}.tmp"));
    let written = std::fs::File::create(&temp_receipt).and_then(|mut file| {
        file.write_all(&receipt.encode())?;
        file.sync_all()
    });
    if written.is_err() {
        let _ = std::fs::remove_dir_all(&staging);
        let _ = std::fs::remove_file(&temp_receipt);
        return None;
    }
    if std::fs::rename(&temp_receipt, receipt_path(&dir)).is_err() {
        let _ = std::fs::remove_dir_all(&staging);
        let _ = std::fs::remove_file(&temp_receipt);
        return None;
    }
    if std::fs::rename(&staging, &dir).is_err() {
        let _ = std::fs::remove_dir_all(&staging);
        if !dir.is_dir() {
            let _ = std::fs::remove_file(receipt_path(&dir));
            return None;
        }
    }
    Some(())
}

pub(crate) async fn publish(
    root: &Path,
    facts: &TrustedFacts,
    sha: &str,
    sparse: &str,
    sparse_patterns: &[String],
    cone: bool,
    workspace: &Path,
) -> Option<()> {
    let root = root.to_path_buf();
    let facts = facts.clone();
    let sha = sha.to_owned();
    let sparse = sparse.to_owned();
    let sparse_patterns = sparse_patterns.to_vec();
    let workspace = workspace.to_path_buf();
    tokio::task::spawn_blocking(move || {
        publish_now(
            &root,
            &facts,
            &sha,
            &sparse,
            &sparse_patterns,
            cone,
            &workspace,
        )
    })
    .await
    .ok()
    .flatten()
}

#[cfg(test)]
mod tests {
    use super::key;

    #[test]
    fn the_seed_key_uses_order_depth_and_mode() {
        let first = key("a", "depth=1", &["keep/".to_owned()], true);
        assert_ne!(first, key("b", "depth=1", &["keep/".to_owned()], true));
        assert_ne!(first, key("a", "full", &["keep/".to_owned()], true));
        assert_ne!(first, key("a", "depth=1", &["keep/".to_owned()], false));
        assert_ne!(
            first,
            key("a", "depth=1", &["keep/".to_owned(), "x/".to_owned()], true)
        );
        assert_ne!(
            first,
            key("a", "depth=1", &["x/".to_owned(), "keep/".to_owned()], true)
        );
    }
}
