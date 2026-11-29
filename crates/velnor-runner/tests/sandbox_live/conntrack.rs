// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use super::support::{
    Bind, Cleaned, Sandbox, cleanup, joined, nothing_left, text, unstarted, wait_until,
};

const CONNTRACK: &str = "/usr/sbin/conntrack";

const SEND: &str = "import socket\ns = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)\ns.connect(('1.1.1.1', 9))\ns.send(b'x')\n";

fn peer_of(sandbox: &Sandbox) -> String {
    let output = unstarted(
        Command::new("ip")
            .args(["-n", &format!("velnor-job-{}", sandbox.reservation)])
            .args(["-4", "-o", "addr", "show", "dev", "eth0"])
            .output(),
    );
    String::from_utf8_lossy(&output.stdout)
        .split_whitespace()
        .nth(3)
        .and_then(|address| address.split('/').next())
        .unwrap_or_default()
        .to_owned()
}

fn entries(peer: &str) -> usize {
    ["--orig-src", "--orig-dst"]
        .iter()
        .map(|direction| {
            let output = unstarted(
                Command::new("conntrack")
                    .args(["-L", direction, peer])
                    .output(),
            );
            String::from_utf8_lossy(&output.stdout).lines().count()
        })
        .sum()
}

#[test]
fn the_conntrack_entries_of_a_job_are_gone_before_its_slot_is_reused() {
    let sandbox = Sandbox::new("conntrack-reuse");
    let script = format!("python3 -c \"{SEND}\"; until [ -e /work/go ]; do sleep 0.05; done");
    let child = sandbox.spawn(&["/bin/sh", "-c", &script]);
    assert!(joined(&sandbox), "the job never started");
    let peer = peer_of(&sandbox);
    assert!(!peer.is_empty(), "the job has no address");
    assert!(
        wait_until(|| entries(&peer) > 0),
        "the job left no conntrack entry to flush"
    );
    assert!(std::fs::write(sandbox.work_dir().join("go"), b"").is_ok());
    let finished = child.map(std::process::Child::wait_with_output);
    assert!(
        finished.is_some_and(|output| output.is_ok_and(|output| output.status.success())),
        "the job did not end"
    );
    assert_eq!(entries(&peer), 0, "an entry of the job outlived its slot");
    assert!(nothing_left(&sandbox));
    assert!(cleanup(&sandbox).status.success());
}

struct Flush {
    directory: PathBuf,
}

impl Flush {
    fn holding(peer: &str) -> Self {
        while Command::new("/usr/bin/umount")
            .args(["-l", CONNTRACK])
            .status()
            .is_ok_and(|status| status.success())
        {}
        let directory = PathBuf::from("/var/tmp/velnor-live-conntrack-flush");
        assert!(std::fs::create_dir_all(&directory).is_ok());
        let _ = std::fs::remove_file(directory.join("entered"));
        let _ = std::fs::remove_file(directory.join("release"));
        let fresh = directory.join("conntrack.new");
        assert!(std::fs::copy(CONNTRACK, &fresh).is_ok());
        assert!(std::fs::rename(&fresh, directory.join("conntrack")).is_ok());
        let wrapper = directory.join("wrapper");
        let script = format!(
            "#!/bin/sh\nif [ \"$1\" = -D ] && [ \"$3\" = {peer} ]; then\n  : > {dir}/entered\n  n=0\n  while [ ! -e {dir}/release ] && [ $n -lt 1200 ]; do sleep 0.05; n=$((n+1)); done\nfi\nexec {dir}/conntrack \"$@\"\n",
            dir = directory.display()
        );
        assert!(std::fs::write(&wrapper, script).is_ok());
        assert!(std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).is_ok());
        let mounted = Command::new("/usr/bin/mount")
            .arg("--bind")
            .arg(&wrapper)
            .arg(CONNTRACK)
            .status();
        assert!(mounted.is_ok_and(|status| status.success()), "mount");
        Self { directory }
    }

    fn entered(&self) -> bool {
        self.directory.join("entered").exists()
    }

    fn release(&self) {
        let _ = std::fs::write(self.directory.join("release"), b"");
    }
}

impl Drop for Flush {
    fn drop(&mut self) {
        self.release();
        let _ = Command::new("/usr/bin/umount")
            .args(["-l", CONNTRACK])
            .status();
    }
}

fn has_link(sandbox: &Sandbox) -> bool {
    unstarted(
        Command::new("ip")
            .args(["-n", &format!("velnor-job-{}", sandbox.reservation)])
            .args(["link", "show", "eth0"])
            .output(),
    )
    .status
    .success()
}

fn waits_for_its_namespace(sandbox: &Sandbox) -> bool {
    wait_until(|| Path::new(&format!("/run/netns/velnor-job-{}", sandbox.reservation)).exists())
}

#[test]
fn a_job_cannot_take_a_slot_while_the_conntrack_entries_of_its_last_job_are_flushed() {
    let first = Sandbox::new("conntrack-flush-first");
    let waiting = "until [ -e /work/go ]; do sleep 0.05; done";
    let child = first.spawn(&["/bin/sh", "-c", waiting]);
    assert!(joined(&first), "the first job never started");
    let peer = peer_of(&first);
    assert!(!peer.is_empty(), "the first job has no address");
    let flush = Flush::holding(&peer);
    assert!(std::fs::write(first.work_dir().join("go"), b"").is_ok());
    assert!(wait_until(|| flush.entered()), "the flush never began");
    let second = Sandbox::new("conntrack-flush-second");
    let script = format!("python3 -c \"{SEND}\"; {waiting}");
    let next = second.spawn(&["/bin/sh", "-c", &script]);
    assert!(
        waits_for_its_namespace(&second),
        "the second job never began"
    );
    std::thread::sleep(Duration::from_secs(2));
    assert!(
        !has_link(&second),
        "the second job took a slot while the flush of the first one ran"
    );
    flush.release();
    assert!(joined(&second), "the second job never started");
    let reused = peer_of(&second);
    assert_eq!(reused, peer, "the second job did not reuse the slot");
    assert!(
        wait_until(|| entries(&reused) > 0),
        "the flush of the first job deleted the flows of the second"
    );
    assert!(std::fs::write(second.work_dir().join("go"), b"").is_ok());
    for process in [child, next] {
        let finished = process.map(std::process::Child::wait_with_output);
        assert!(
            finished.is_some_and(|output| output.is_ok_and(|output| output.status.success())),
            "a job did not end"
        );
    }
    assert!(nothing_left(&first) && nothing_left(&second));
    assert!(cleanup(&first).status.success() && cleanup(&second).status.success());
}

const WAITING: &str = "until [ -e /work/go ]; do sleep 0.05; done";

fn root_of(sandbox: &Sandbox) -> PathBuf {
    Path::new("/run/velnor-sandbox").join(sandbox.reservation.to_string())
}

fn slot_of(sandbox: &Sandbox) -> String {
    std::fs::read_to_string(root_of(sandbox).join("slot"))
        .unwrap_or_default()
        .trim()
        .to_owned()
}

fn has_veth(slot: &str) -> bool {
    Path::new("/sys/class/net")
        .join(format!("vj{slot}"))
        .exists()
}

fn ended(child: Option<std::process::Child>) -> bool {
    child
        .map(std::process::Child::wait_with_output)
        .is_some_and(|output| output.is_ok())
}

fn foreign_peer_in_the_namespace_of(sandbox: &Sandbox) -> bool {
    let namespace = format!("velnor-job-{}", sandbox.reservation);
    let steps: [&[&str]; 2] = [
        &["netns", "add", &namespace],
        &[
            "link",
            "add",
            "vjforeign",
            "type",
            "veth",
            "peer",
            "name",
            "eth0",
            "netns",
            &namespace,
        ],
    ];
    steps.iter().all(|arguments| {
        unstarted(Command::new("ip").args(*arguments).output())
            .status
            .success()
    })
}

#[test]
fn a_repeated_cleanup_of_a_wedged_job_leaves_the_veth_and_flows_of_the_job_on_its_slot() {
    let first = Sandbox::new("slot-wedged-first");
    let second = Sandbox::new("slot-wedged-second");
    let _cleaned = (Cleaned(&first), Cleaned(&second));
    let waiting = first.spawn(&["/bin/sh", "-c", WAITING]);
    assert!(joined(&first), "the first job never started");
    let slot = slot_of(&first);
    assert!(!slot.is_empty(), "the first job has no slot");
    let wedge = root_of(&first).join("wedge");
    assert!(std::fs::create_dir_all(&wedge).is_ok());
    let mount = Bind::at(&wedge);
    let wedged = cleanup(&first);
    assert_eq!(wedged.status.code(), Some(70), "{}", text(&wedged));
    assert!(ended(waiting), "the first job did not end");
    assert!(
        !root_of(&first).join("slot").exists(),
        "the cleanup kept the record of a slot it had released"
    );
    let script = format!("python3 -c \"{SEND}\"; {WAITING}");
    let next = second.spawn(&["/bin/sh", "-c", &script]);
    assert!(joined(&second), "the second job never started");
    assert_eq!(
        slot_of(&second),
        slot,
        "the second job did not reuse the slot"
    );
    let peer = peer_of(&second);
    assert!(
        wait_until(|| entries(&peer) > 0),
        "the second job left no conntrack entry"
    );
    assert!(std::fs::write(root_of(&first).join("slot"), &slot).is_ok());
    assert!(
        foreign_peer_in_the_namespace_of(&first),
        "the test could not recreate the namespace of the first job"
    );
    let repeated = cleanup(&first);
    assert_eq!(repeated.status.code(), Some(70), "{}", text(&repeated));
    assert!(
        has_veth(&slot),
        "the repeated cleanup of the first job deleted the veth of the second"
    );
    assert!(
        entries(&peer) > 0,
        "the repeated cleanup of the first job flushed the flows of the second"
    );
    assert!(
        !root_of(&first).join("slot").exists(),
        "the repeated cleanup kept a stale record"
    );
    assert!(
        !Path::new(&format!("/run/netns/velnor-job-{}", first.reservation)).exists(),
        "the repeated cleanup kept the namespace of the first job"
    );
    drop(mount);
    assert!(std::fs::write(second.work_dir().join("go"), b"").is_ok());
    assert!(ended(next), "the second job did not end");
    assert!(cleanup(&first).status.success() && cleanup(&second).status.success());
    assert!(nothing_left(&first) && nothing_left(&second));
}

fn injected(peer: &str) -> bool {
    unstarted(
        Command::new("conntrack")
            .args(["-I", "-p", "udp", "-s", peer, "-d", "1.1.1.1"])
            .args(["--sport", "40000", "--dport", "9", "-t", "600"])
            .output(),
    )
    .status
    .success()
}

#[test]
fn a_job_starting_on_a_slot_finds_no_conntrack_entry_left_by_the_job_before_it() {
    let first = Sandbox::new("slot-stale-first");
    let second = Sandbox::new("slot-stale-second");
    let _cleaned = (Cleaned(&first), Cleaned(&second));
    let waiting = first.spawn(&["/bin/sh", "-c", WAITING]);
    assert!(joined(&first), "the first job never started");
    let slot = slot_of(&first);
    let peer = peer_of(&first);
    assert!(!peer.is_empty(), "the first job has no address");
    assert!(std::fs::write(first.work_dir().join("go"), b"").is_ok());
    assert!(ended(waiting), "the first job did not end");
    let cleaned = cleanup(&first);
    assert!(cleaned.status.success(), "{}", text(&cleaned));
    assert!(injected(&peer), "the test could not leave an entry behind");
    assert!(entries(&peer) > 0, "no entry was left behind");
    let next = second.spawn(&["/bin/sh", "-c", WAITING]);
    assert!(joined(&second), "the second job never started");
    assert_eq!(
        slot_of(&second),
        slot,
        "the second job did not reuse the slot"
    );
    assert_eq!(
        entries(&peer),
        0,
        "the second job inherited an entry of the job before it"
    );
    assert!(std::fs::write(second.work_dir().join("go"), b"").is_ok());
    assert!(ended(next), "the second job did not end");
    assert!(cleanup(&second).status.success());
    assert!(nothing_left(&first) && nothing_left(&second));
}
