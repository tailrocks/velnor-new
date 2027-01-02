// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::io::Write;
use std::os::unix::net::{UnixListener, UnixStream};

use velnor_cow::{CowEngine, CowPolicy};

use crate::support::{TestResult, write};

#[test]
fn clone_tree_skips_unix_sockets_and_keeps_them_usable_in_the_source() -> TestResult {
    let dir = tempfile::tempdir()?;
    let base = dir.path();
    let (src, dst) = (base.join("src"), base.join("dst"));
    write(&src, "keep.txt", b"keep")?;
    write(&src, "nested/inner.txt", b"inner")?;
    let listener = UnixListener::bind(src.join("git.sock"))?;

    let report = CowEngine::clone_tree(&src, &dst, CowPolicy::Fallback, 2)?;
    assert_eq!(report.sockets_skipped, 1);
    assert_eq!(report.files_cloned + report.files_copied, 2);
    assert_eq!(report.dirs, 1);
    assert_eq!(report.symlinks, 0);

    assert!(fs::symlink_metadata(dst.join("git.sock")).is_err());
    assert!(fs::symlink_metadata(src.join("git.sock")).is_ok());
    assert_eq!(fs::read(dst.join("keep.txt"))?, b"keep");
    assert_eq!(fs::read(dst.join("nested/inner.txt"))?, b"inner");

    let mut client = UnixStream::connect(src.join("git.sock"))?;
    let (mut server, _) = listener.accept()?;
    client.write_all(b"ping")?;
    let mut buffer = [0; 4];
    std::io::Read::read_exact(&mut server, &mut buffer)?;
    assert_eq!(&buffer, b"ping");
    Ok(())
}
