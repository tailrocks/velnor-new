// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs::File;
use std::io::Write;
use std::os::fd::OwnedFd;

use rustix::io::{FdFlags, fcntl_getfd};

use super::{Started, pipe};

fn own() -> (u32, u32) {
    (
        rustix::process::getuid().as_raw(),
        rustix::process::getgid().as_raw(),
    )
}

#[test]
fn the_byte_the_runner_announces_is_seen_by_the_parent() {
    let (writer, watch) = pipe(own().0, own().1).expect("a pipe");
    let started = Started::to(File::from(OwnedFd::from(writer)));
    started.announce();
    drop(started);
    assert!(watch.seen());
}

#[test]
fn a_runner_that_ends_without_announcing_is_not_seen() {
    let (writer, watch) = pipe(own().0, own().1).expect("a pipe");
    drop(writer);
    assert!(!watch.seen());
}

#[test]
fn a_byte_that_is_not_the_announcement_is_not_seen() {
    let (mut writer, watch) = pipe(own().0, own().1).expect("a pipe");
    writer.write_all(b"x").expect("a write");
    drop(writer);
    assert!(!watch.seen());
}

#[test]
fn the_writing_end_survives_the_exec_into_the_runner() {
    let (writer, _watch) = pipe(own().0, own().1).expect("a pipe");
    let flags = fcntl_getfd(&writer).expect("descriptor flags");
    assert!(!flags.contains(FdFlags::CLOEXEC));
}

#[test]
fn without_the_environment_the_runner_announces_nothing() {
    assert!(Started::from_environment().0.is_none());
    Started::none().announce();
}

#[cfg(target_os = "linux")]
#[test]
fn only_the_user_of_the_job_may_open_the_writing_end_again() {
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::MetadataExt;

    let (writer, _watch) = pipe(own().0, own().1).expect("a pipe");
    let metadata =
        std::fs::metadata(format!("/proc/self/fd/{}", writer.as_raw_fd())).expect("stat");
    assert_eq!((metadata.uid(), metadata.gid()), own());
    assert_eq!(metadata.mode() & 0o777, 0o200);
}
