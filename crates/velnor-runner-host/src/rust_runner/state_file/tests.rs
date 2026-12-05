// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;

use super::read_bounded;

fn within_a_deadline(path: &Path) -> std::io::Result<Vec<u8>> {
    let (sender, receiver) = mpsc::channel();
    let owned = path.to_path_buf();
    std::thread::spawn(move || {
        let _ = sender.send(read_bounded(&owned, 64));
    });
    receiver
        .recv_timeout(Duration::from_secs(10))
        .expect("the read stayed blocked")
}

#[test]
fn a_regular_file_is_read_up_to_the_limit() -> Result<(), Box<dyn std::error::Error>> {
    let directory = tempfile::tempdir()?;
    let file = directory.path().join("record");
    std::fs::write(&file, "x".repeat(100))?;
    assert_eq!(within_a_deadline(&file)?.len(), 64);
    Ok(())
}

#[test]
fn a_fifo_is_refused_without_blocking() -> Result<(), Box<dyn std::error::Error>> {
    let directory = tempfile::tempdir()?;
    let fifo = directory.path().join("record");
    let name = CString::new(fifo.as_os_str().as_bytes())?;
    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
    assert!(within_a_deadline(&fifo).is_err());
    Ok(())
}

#[test]
fn a_symlink_is_refused() -> Result<(), Box<dyn std::error::Error>> {
    let directory = tempfile::tempdir()?;
    let target = directory.path().join("target");
    std::fs::write(&target, "data")?;
    let link = directory.path().join("record");
    std::os::unix::fs::symlink(&target, &link)?;
    assert!(within_a_deadline(&link).is_err());
    Ok(())
}

#[test]
fn a_missing_file_keeps_its_not_found_kind() {
    let error = read_bounded(Path::new("/nonexistent/velnor-state-file"), 8).err();
    assert_eq!(
        error.map(|error| error.kind()),
        Some(std::io::ErrorKind::NotFound)
    );
}
