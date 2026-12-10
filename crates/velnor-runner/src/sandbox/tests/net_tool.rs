// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use rustix::process::{Pid, test_kill_process};

use super::super::mountinfo::device_of;
use super::super::net::tool::{
    NetError, holding, lock_within, reaped, tool_with_input, tool_within,
};
use super::super::net::{owned_by, peer_index};

fn scratch(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("velnor-net-{name}-{}", std::process::id()))
}

#[test]
fn the_peer_of_a_veth_is_read_from_the_eth0_of_its_namespace_and_nowhere_else() {
    let links = "1: lo: <LOOPBACK,UP,LOWER_UP> mtu 65536 qdisc noqueue state UNKNOWN mode DEFAULT group default qlen 1000\\    link/loopback 00:00:00:00:00:00 brd 00:00:00:00:00:00\n2: eth0@if17: <BROADCAST,MULTICAST,UP,LOWER_UP> mtu 1500 qdisc noqueue state UP mode DEFAULT group default qlen 1000\\    link/ether 02:00:00:00:00:01 brd ff:ff:ff:ff:ff:ff link-netnsid 0\n";
    assert_eq!(peer_index(links), Some(17));
    assert_eq!(
        peer_index("1: lo: <LOOPBACK,UP,LOWER_UP> mtu 65536\n"),
        None
    );
    assert_eq!(peer_index("2: vj3@if4: <BROADCAST> mtu 1500\n"), None);
    assert_eq!(
        peer_index("3: lo: <LOOPBACK> mtu 65536 alias eth0@if9\n"),
        None
    );
    assert_eq!(peer_index(""), None);
}

#[test]
fn a_veth_is_owned_only_when_both_indexes_are_known_and_equal() {
    assert!(owned_by(Some(7), Some(7)));
    assert!(!owned_by(Some(7), Some(8)));
    assert!(!owned_by(Some(7), None));
    assert!(!owned_by(None, Some(7)));
    assert!(!owned_by(None, None));
}

#[test]
fn a_tool_that_hangs_is_killed_at_its_deadline_and_its_stderr_is_kept() {
    let file = scratch("pid");
    let _ = std::fs::remove_file(&file);
    let started = Instant::now();
    let hung = tool_within(
        "/bin/sh",
        &[
            "-c",
            "echo $$ > \"$0\"; echo diagnostic >&2; exec sleep 60",
            &file.display().to_string(),
        ],
        Duration::from_secs(2),
    );
    let pid = std::fs::read_to_string(&file)
        .ok()
        .and_then(|text| text.trim().parse::<i32>().ok())
        .and_then(Pid::from_raw);
    let _ = std::fs::remove_file(&file);
    let error = hung.err();
    let typed = error
        .as_ref()
        .and_then(|error| error.downcast_ref::<NetError>());
    assert!(
        matches!(typed, Some(NetError::ToolTimeout { stderr, .. }) if stderr == "diagnostic"),
        "{error:?}"
    );
    assert!(
        started.elapsed() < Duration::from_secs(20),
        "a hung tool held the caller for {:?}",
        started.elapsed()
    );
    assert!(pid.is_some(), "the tool never started");
    assert!(
        pid.is_some_and(|pid| test_kill_process(pid).is_err()),
        "the killed tool is still running"
    );
    assert_eq!(
        tool_within("/bin/echo", &["ok"], Duration::from_secs(30))
            .ok()
            .as_deref(),
        Some("ok\n")
    );
}

#[test]
fn an_input_reaches_the_tool_and_its_output_comes_back() {
    let answered = tool_with_input("/bin/cat", &[], Some(b"ruleset"), Duration::from_secs(30));
    assert_eq!(answered.ok().as_deref(), Some("ruleset"));
}

#[test]
fn a_child_that_does_not_exit_within_the_grace_is_reported_and_one_that_does_is_reaped() {
    let child = Command::new("/bin/sleep")
        .arg("60")
        .stdin(Stdio::null())
        .spawn();
    assert!(child.is_ok(), "sleep did not start");
    if let Ok(mut child) = child {
        assert!(
            !reaped(&mut child, Duration::from_millis(100)),
            "a running child was reported as gone"
        );
        let _ = child.kill();
        assert!(reaped(&mut child, Duration::from_secs(10)));
    }
}

#[test]
fn a_lock_that_stays_held_fails_the_waiter_with_a_typed_error_naming_the_holder() {
    let file = scratch("lock");
    let held = lock_within(&file, Duration::from_secs(5));
    assert!(held.is_ok(), "the first lock failed");
    let started = Instant::now();
    let waiter = lock_within(&file, Duration::from_millis(300));
    let error = waiter.err();
    let typed = error
        .as_ref()
        .and_then(|error| error.downcast_ref::<NetError>());
    assert!(
        matches!(typed, Some(NetError::LockTimeout { .. })),
        "{error:?}"
    );
    assert!(started.elapsed() < Duration::from_secs(10));
    #[cfg(target_os = "linux")]
    assert!(
        error.is_some_and(|error| error
            .to_string()
            .contains(&format!("pid {}", std::process::id()))),
        "the error does not name the holder"
    );
    drop(held);
    assert!(lock_within(&file, Duration::from_secs(5)).is_ok());
    let _ = std::fs::remove_file(&file);
}

#[test]
fn a_lock_is_held_by_the_process_on_its_device_and_inode_and_by_no_other_file() {
    let locks = "1: FLOCK  ADVISORY  WRITE 411 fe:01:777 0 EOF\n2: FLOCK  ADVISORY  WRITE 512 08:02:777 0 EOF\n3: POSIX  ADVISORY  WRITE 613 fe:01:778 0 EOF\n4: -> FLOCK  ADVISORY  WRITE 714 fe:01:777 0 EOF\n";
    assert_eq!(holding(locks, (0xfe, 0x01), 777), ["411"]);
    assert_eq!(holding(locks, (0x08, 0x02), 777), ["512"]);
    assert_eq!(holding(locks, (0x09, 0x01), 777), Vec::<&str>::new());
    assert_eq!(holding(locks, (0xfe, 0x01), 999), Vec::<&str>::new());
}

#[test]
fn the_device_of_a_file_is_the_one_of_the_longest_mount_that_holds_it() {
    let table = "22 1 254:1 / / rw - ext4 /dev/vda1 rw\n40 22 0:48 /locks /var/lib/velnor/locks rw - btrfs /dev/vda2 rw,subvolid=257\n41 22 0:50 / /var/lib/velnor rw - btrfs /dev/vda2 rw,subvolid=5\n";
    let device = |path: &str| device_of(table, std::path::Path::new(path));
    assert_eq!(device("/var/lib/velnor/locks/net.lock"), Some((0, 48)));
    assert_eq!(device("/var/lib/velnor/bin/x"), Some((0, 50)));
    assert_eq!(device("/run/net.lock"), Some((254, 1)));
    assert_eq!(device_of("", std::path::Path::new("/run/net.lock")), None);
}
