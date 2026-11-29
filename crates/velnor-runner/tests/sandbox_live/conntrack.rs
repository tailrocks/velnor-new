// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::process::Command;

use super::support::{Sandbox, cleanup, joined, nothing_left, unstarted, wait_until};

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
