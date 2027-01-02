// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs::{self, Permissions};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::os::unix::net::UnixListener;
use std::path::Path;

use velnor_cow::{CowEngine, CowError, CowPolicy, EntryKind, ReceiptV3};

use crate::support::{TestResult, make_fifo, sorted_names, write};

fn mode_of(path: &Path) -> TestResult<u32> {
    Ok(fs::symlink_metadata(path)?.permissions().mode() & 0o7777)
}

fn set_mode(path: &Path, mode: u32) -> TestResult {
    fs::set_permissions(path, Permissions::from_mode(mode))?;
    Ok(())
}

fn tree_fixture(root: &Path) -> TestResult {
    write(root, "a.txt", b"alpha")?;
    write(root, "dir/b.txt", b"beta")?;
    fs::create_dir_all(root.join("empty"))?;
    set_mode(&root.join("a.txt"), 0o640)?;
    set_mode(&root.join("dir"), 0o750)?;
    set_mode(&root.join("dir/b.txt"), 0o600)?;
    set_mode(&root.join("empty"), 0o700)?;
    symlink("a.txt", root.join("link"))?;
    Ok(())
}

fn seal(mut body: Vec<u8>) -> Vec<u8> {
    let checksum = blake3::hash(&body);
    body.extend_from_slice(checksum.as_bytes());
    body
}

fn assert_invalid(result: Result<ReceiptV3, CowError>) -> TestResult {
    match result {
        Err(CowError::InvalidReceipt { .. }) => Ok(()),
        other => Err(format!("expected InvalidReceipt, got {other:?}").into()),
    }
}

fn assert_mismatch(receipt: &ReceiptV3, root: &Path) -> TestResult {
    match receipt.verify_tree(root) {
        Err(CowError::ReceiptMismatch { path }) => {
            assert_eq!(path, root);
            Ok(())
        }
        other => Err(format!("expected ReceiptMismatch, got {other:?}").into()),
    }
}

#[test]
fn receipt_records_the_tree_without_following_links_or_sockets() -> TestResult {
    let dir = tempfile::tempdir()?;
    let base = dir.path();
    let src = base.join("src");
    tree_fixture(&src)?;
    let listener = UnixListener::bind(src.join("git.sock"))?;

    let receipt = ReceiptV3::of_tree(&src)?;
    let entries = receipt.entries();
    let paths: Vec<Vec<u8>> = entries.iter().map(|entry| entry.path.clone()).collect();
    assert_eq!(
        paths,
        [
            b"a.txt".to_vec(),
            b"dir".to_vec(),
            b"dir/b.txt".to_vec(),
            b"empty".to_vec(),
            b"link".to_vec(),
        ]
    );
    assert_eq!(entries[0].kind, EntryKind::File);
    assert_eq!(entries[0].mode, mode_of(&src.join("a.txt"))?);
    assert_eq!(entries[0].size, 5);
    assert_eq!(entries[0].hash, *blake3::hash(b"alpha").as_bytes());
    assert_eq!(entries[1].kind, EntryKind::Directory);
    assert_eq!(entries[1].mode, mode_of(&src.join("dir"))?);
    assert_eq!(entries[1].size, 0);
    assert_eq!(entries[1].hash, *blake3::hash(b"").as_bytes());
    assert_eq!(entries[2].kind, EntryKind::File);
    assert_eq!(entries[2].mode, mode_of(&src.join("dir/b.txt"))?);
    assert_eq!(entries[2].size, 4);
    assert_eq!(entries[2].hash, *blake3::hash(b"beta").as_bytes());
    assert_eq!(entries[3].kind, EntryKind::Directory);
    assert_eq!(entries[3].mode, mode_of(&src.join("empty"))?);
    assert_eq!(entries[4].kind, EntryKind::Symlink);
    assert_eq!(entries[4].size, 5);
    assert_eq!(entries[4].hash, *blake3::hash(b"a.txt").as_bytes());

    let bytes = receipt.encode();
    let decoded = ReceiptV3::decode(&bytes)?;
    assert_eq!(decoded, receipt);
    assert_eq!(decoded.encode(), bytes);
    assert_eq!(decoded.entries(), entries);
    assert_eq!(decoded.root_hash(), receipt.root_hash());
    assert_eq!(
        decoded.root_hex(),
        blake3::Hash::from_bytes(receipt.root_hash())
            .to_hex()
            .to_string()
    );

    let dst = base.join("dst");
    CowEngine::clone_tree(&src, &dst, CowPolicy::Fallback, 2)?;
    assert_eq!(ReceiptV3::of_tree(&dst)?, receipt);
    assert!(fs::symlink_metadata(dst.join("git.sock")).is_err());
    UnixListener::bind(dst.join("other.sock"))?;
    assert_eq!(ReceiptV3::of_tree(&dst)?, receipt);
    drop(listener);

    let reordered = base.join("reordered");
    fs::create_dir_all(&reordered)?;
    symlink("a.txt", reordered.join("link"))?;
    fs::create_dir_all(reordered.join("empty"))?;
    write(&reordered, "dir/b.txt", b"beta")?;
    write(&reordered, "a.txt", b"alpha")?;
    set_mode(&reordered.join("dir/b.txt"), 0o600)?;
    set_mode(&reordered.join("dir"), 0o750)?;
    set_mode(&reordered.join("empty"), 0o700)?;
    set_mode(&reordered.join("a.txt"), 0o640)?;
    let other = ReceiptV3::of_tree(&reordered)?;
    assert_eq!(other.root_hash(), receipt.root_hash());
    assert_eq!(other.entries(), receipt.entries());
    Ok(())
}

#[test]
fn receipt_rejects_corrupted_truncated_and_trailing_bytes() -> TestResult {
    let dir = tempfile::tempdir()?;
    let src = dir.path().join("src");
    tree_fixture(&src)?;
    let bytes = ReceiptV3::of_tree(&src)?.encode();
    let body = bytes[..bytes.len() - 32].to_vec();

    assert_invalid(ReceiptV3::decode(&[]))?;
    assert_invalid(ReceiptV3::decode(&bytes[..bytes.len() - 1]))?;
    let mut flipped_body = bytes.clone();
    flipped_body[10] ^= 0xff;
    assert_invalid(ReceiptV3::decode(&flipped_body))?;
    let mut flipped_checksum = bytes.clone();
    let last = flipped_checksum.len() - 1;
    flipped_checksum[last] ^= 0x01;
    assert_invalid(ReceiptV3::decode(&flipped_checksum))?;

    let mut wrong_magic = body.clone();
    wrong_magic[0] = b'X';
    assert_invalid(ReceiptV3::decode(&seal(wrong_magic)))?;
    let mut wrong_version = body.clone();
    wrong_version[4..8].copy_from_slice(&4_u32.to_le_bytes());
    assert_invalid(ReceiptV3::decode(&seal(wrong_version)))?;
    let mut wrong_root = body.clone();
    wrong_root[8] ^= 0x01;
    assert_invalid(ReceiptV3::decode(&seal(wrong_root)))?;
    let mut trailing = body.clone();
    trailing.push(0);
    assert_invalid(ReceiptV3::decode(&seal(trailing)))?;
    Ok(())
}

#[test]
fn write_atomic_replaces_receipts_without_leftovers_and_never_follows_a_link() -> TestResult {
    let dir = tempfile::tempdir()?;
    let base = dir.path();
    let src = base.join("src");
    tree_fixture(&src)?;
    let receipt = ReceiptV3::of_tree(&src)?;
    let path = base.join("receipt.vnr3");
    receipt.write_atomic(&path)?;
    assert_eq!(ReceiptV3::read(&path)?, receipt);
    assert_eq!(sorted_names(base)?, ["receipt.vnr3", "src"]);
    receipt.verify_tree(&src)?;

    write(&src, "a.txt", b"alphA")?;
    let updated = ReceiptV3::of_tree(&src)?;
    assert_ne!(updated, receipt);
    updated.write_atomic(&path)?;
    assert_eq!(ReceiptV3::read(&path)?, updated);
    assert_eq!(sorted_names(base)?, ["receipt.vnr3", "src"]);
    assert_mismatch(&receipt, &src)?;
    updated.verify_tree(&src)?;

    let target = base.join("target");
    fs::write(&target, b"original")?;
    let link = base.join("receipt-link");
    symlink("target", &link)?;
    updated.write_atomic(&link)?;
    assert!(fs::symlink_metadata(&link)?.file_type().is_file());
    assert_eq!(fs::read(&target)?, b"original");
    assert_eq!(ReceiptV3::read(&link)?, updated);

    let alias = base.join("alias");
    symlink("receipt.vnr3", &alias)?;
    match ReceiptV3::read(&alias) {
        Err(CowError::Io { path, .. }) => assert_eq!(path, alias),
        other => panic!("expected Io for a symlinked receipt path, got {other:?}"),
    }

    let orphan = base.join("missing-parent").join("receipt.vnr3");
    match updated.write_atomic(&orphan) {
        Err(CowError::Io { path, .. }) => assert_eq!(path, orphan),
        other => panic!("expected Io for a missing parent, got {other:?}"),
    }
    assert!(fs::symlink_metadata(orphan).is_err());
    Ok(())
}

#[test]
fn verify_tree_detects_every_content_metadata_and_entry_change() -> TestResult {
    let dir = tempfile::tempdir()?;
    let src = dir.path().join("src");
    tree_fixture(&src)?;
    let receipt = ReceiptV3::of_tree(&src)?;
    receipt.verify_tree(&src)?;

    write(&src, "a.txt", b"alphA")?;
    assert_mismatch(&receipt, &src)?;
    write(&src, "a.txt", b"alpha-longer")?;
    assert_mismatch(&receipt, &src)?;
    write(&src, "a.txt", b"alpha")?;
    receipt.verify_tree(&src)?;

    write(&src, "extra.txt", b"")?;
    assert_mismatch(&receipt, &src)?;
    fs::remove_file(src.join("extra.txt"))?;
    receipt.verify_tree(&src)?;

    fs::create_dir(src.join("extra-dir"))?;
    assert_mismatch(&receipt, &src)?;
    fs::remove_dir(src.join("extra-dir"))?;
    receipt.verify_tree(&src)?;

    fs::remove_file(src.join("dir/b.txt"))?;
    fs::remove_dir(src.join("dir"))?;
    assert_mismatch(&receipt, &src)?;
    fs::create_dir(src.join("dir"))?;
    write(&src, "dir/b.txt", b"beta")?;
    set_mode(&src.join("dir"), 0o750)?;
    set_mode(&src.join("dir/b.txt"), 0o600)?;
    receipt.verify_tree(&src)?;

    fs::remove_file(src.join("link"))?;
    symlink("b.txt", src.join("link"))?;
    assert_mismatch(&receipt, &src)?;
    fs::remove_file(src.join("link"))?;
    symlink("a.txt", src.join("link"))?;
    receipt.verify_tree(&src)?;

    fs::remove_file(src.join("a.txt"))?;
    symlink("dir", src.join("a.txt"))?;
    assert_mismatch(&receipt, &src)?;
    fs::remove_file(src.join("a.txt"))?;
    write(&src, "a.txt", b"alpha")?;
    set_mode(&src.join("a.txt"), 0o640)?;
    receipt.verify_tree(&src)?;

    set_mode(&src.join("a.txt"), 0o644)?;
    assert_mismatch(&receipt, &src)?;
    set_mode(&src.join("a.txt"), 0o640)?;
    set_mode(&src.join("empty"), 0o755)?;
    assert_mismatch(&receipt, &src)?;
    Ok(())
}

#[test]
fn read_refuses_fifos_and_directories_without_blocking() -> TestResult {
    let dir = tempfile::tempdir()?;
    let base = dir.path();
    let pipe = base.join("receipt.fifo");
    make_fifo(&pipe)?;
    let (sender, receiver) = std::sync::mpsc::channel();
    let fifo = pipe.clone();
    std::thread::spawn(move || {
        let _ = sender.send(ReceiptV3::read(&fifo));
    });
    match receiver.recv_timeout(std::time::Duration::from_secs(10)) {
        Ok(Err(CowError::Io { path, .. })) => assert_eq!(path, pipe),
        Ok(other) => panic!("expected Io for a FIFO receipt path, got {other:?}"),
        Err(error) => panic!("receipt read blocked on a FIFO: {error}"),
    }
    match ReceiptV3::read(base) {
        Err(CowError::Io { path, .. }) => assert_eq!(path, base),
        other => panic!("expected Io for a directory receipt path, got {other:?}"),
    }
    Ok(())
}
