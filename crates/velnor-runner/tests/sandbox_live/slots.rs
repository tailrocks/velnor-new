// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs::OpenOptions;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use rustix::fs::{FlockOperation, flock};

use super::conntrack::{WAITING, ended, entries, has_veth, injected, peer_of, root_of, slot_of};
use super::support::{
    Cleaned, RUNNER, Sandbox, cleanup, joined, nothing_left, succeeded, text, unstarted, wait_until,
};
use super::wrapper::Wrapped;

const LOCK: &str = "/var/lib/velnor/locks/net.lock";
const BOOT_ID: &str = "/proc/sys/kernel/random/boot_id";
const SLOTS: u32 = 1 << 15;

fn ip(arguments: &[&str]) -> bool {
    unstarted(Command::new("ip").args(arguments).output())
        .status
        .success()
}

fn ifindex(slot: &str) -> String {
    std::fs::read_to_string(format!("/sys/class/net/vj{slot}/ifindex"))
        .unwrap_or_default()
        .trim()
        .to_owned()
}

fn lowest_free_slot() -> String {
    (0_u32..SLOTS)
        .map(|slot| slot.to_string())
        .find(|slot| !has_veth(slot))
        .unwrap_or_default()
}

fn netns_of(sandbox: &Sandbox) -> String {
    format!("velnor-job-{}", sandbox.reservation)
}

fn has_netns(sandbox: &Sandbox) -> bool {
    Path::new("/run/netns").join(netns_of(sandbox)).exists()
}

fn has_eth0(sandbox: &Sandbox) -> bool {
    ip(&["-n", &netns_of(sandbox), "link", "show", "eth0"])
}

fn holds_the_lock(pid: u32) -> bool {
    std::fs::read_dir(format!("/proc/{pid}/fd"))
        .into_iter()
        .flatten()
        .flatten()
        .any(|entry| std::fs::read_link(entry.path()).is_ok_and(|target| target == Path::new(LOCK)))
}

struct Recorded(PathBuf);

impl Recorded {
    fn plant(slot: &str, boot: &str) -> Self {
        if let Some(directory) = Path::new(LOCK).parent() {
            let _ = std::fs::create_dir_all(directory);
        }
        let path = Path::new(LOCK).with_file_name(format!("net-stuck-{slot}"));
        assert!(
            std::fs::write(&path, boot).is_ok(),
            "the test could not record the quarantine"
        );
        Self(path)
    }
}

impl Drop for Recorded {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn the_slot_a_job_is_given_over_a_quarantine_of(boot: &str, name: &str) -> (String, String) {
    let job = Sandbox::new(name);
    let planted = lowest_free_slot();
    let _record = Recorded::plant(&planted, boot);
    let _cleaned = Cleaned(&job);
    let waiting = job.spawn(&["/bin/sh", "-c", WAITING]);
    assert!(joined(&job), "the job never started");
    let taken = slot_of(&job);
    assert!(std::fs::write(job.work_dir().join("go"), b"").is_ok());
    assert!(ended(waiting), "the job did not end");
    assert!(cleanup(&job).status.success());
    assert!(nothing_left(&job));
    (planted, taken)
}

#[test]
fn a_cleanup_decides_ownership_only_after_it_holds_the_slot_lock() {
    let stranger = Sandbox::new("lock-order");
    let _cleaned = Cleaned(&stranger);
    let slot = lowest_free_slot();
    let (namespace, device) = (netns_of(&stranger), format!("vj{slot}"));
    assert!(std::fs::create_dir_all(root_of(&stranger)).is_ok());
    assert!(ip(&["netns", "add", &namespace]));
    assert!(ip(&[
        "link", "add", &device, "type", "veth", "peer", "name", "eth0", "netns", &namespace,
    ]));
    assert!(std::fs::write(root_of(&stranger).join("slot"), &slot).is_ok());
    let holder = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(LOCK);
    assert!(holder.is_ok(), "the test could not open the slot lock");
    let holder = holder.ok();
    assert!(
        holder
            .as_ref()
            .is_some_and(|file| flock(file, FlockOperation::LockExclusive).is_ok()),
        "the test could not take the slot lock"
    );
    let waiting = Command::new(RUNNER)
        .args(["sandbox-cleanup", "--reservation"])
        .arg(stranger.reservation.to_string())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    assert!(waiting.is_ok(), "the cleanup did not start");
    let Ok(mut waiting) = waiting else { return };
    assert!(
        wait_until(|| holds_the_lock(waiting.id())),
        "the cleanup never reached the slot lock"
    );
    assert!(ip(&["link", "del", &device]), "the first veth did not go");
    assert!(
        ip(&[
            "link",
            "add",
            &device,
            "type",
            "veth",
            "peer",
            "name",
            "vjstandin"
        ]),
        "the stand-in of the next job did not start"
    );
    let standin = ifindex(&slot);
    assert_ne!(standin, "", "the stand-in has no index");
    drop(holder);
    let finished = wait_until(|| waiting.try_wait().is_ok_and(|status| status.is_some()));
    if !finished {
        let _ = waiting.kill();
    }
    let output = waiting.wait_with_output();
    let survived = ifindex(&slot) == standin;
    let _ = ip(&["link", "del", &device]);
    assert!(finished, "the cleanup never got past the slot lock");
    assert!(
        output.is_ok_and(|output| output.status.success()),
        "the cleanup failed"
    );
    assert!(
        survived,
        "the cleanup decided on the ownership of the veth before it held the slot lock and deleted the veth of the next job"
    );
    assert!(!root_of(&stranger).join("slot").exists());
    assert!(!has_netns(&stranger));
}

#[test]
fn a_repeated_cleanup_after_a_failed_flush_leaves_the_veth_and_flows_of_the_job_on_its_slot() {
    let first = Sandbox::new("flush-failed-first");
    let second = Sandbox::new("flush-failed-second");
    let _cleaned = (Cleaned(&first), Cleaned(&second));
    let waiting = first.spawn(&["/bin/sh", "-c", WAITING]);
    assert!(joined(&first), "the first job never started");
    let slot = slot_of(&first);
    assert!(!slot.is_empty(), "the first job has no slot");
    let failing = Wrapped::over_conntrack(
        &PathBuf::from("/var/tmp/velnor-live-conntrack-failing"),
        "if [ \"$1\" = -D ]; then echo 'conntrack: forced failure' >&2; exit 2; fi",
    );
    assert!(std::fs::write(first.work_dir().join("go"), b"").is_ok());
    assert!(ended(waiting), "the first job did not end");
    assert!(!has_veth(&slot), "the veth outlived the job");
    assert!(
        root_of(&first).join("slot").exists(),
        "the record of a teardown that failed to flush was removed"
    );
    assert!(has_netns(&first), "the namespace went with a failed flush");
    assert!(
        !has_eth0(&first),
        "the namespace still has the eth0 of a deleted pair"
    );
    drop(failing);
    let next = second.spawn(&["/bin/sh", "-c", WAITING]);
    assert!(joined(&second), "the second job never started");
    assert_eq!(
        slot_of(&second),
        slot,
        "the second job did not reuse the slot"
    );
    let peer = peer_of(&second);
    assert!(injected(&peer), "the test could not leave an entry behind");
    assert!(entries(&peer) > 0, "no entry was left behind");
    let repeated = cleanup(&first);
    assert!(repeated.status.success(), "{}", text(&repeated));
    assert!(
        has_veth(&slot),
        "the retried cleanup of the first job deleted the veth of the second"
    );
    assert!(
        entries(&peer) > 0,
        "the retried cleanup of the first job flushed the flows of the second"
    );
    assert!(!root_of(&first).join("slot").exists());
    assert!(!has_netns(&first));
    assert!(std::fs::write(second.work_dir().join("go"), b"").is_ok());
    assert!(ended(next), "the second job did not end");
    assert!(cleanup(&second).status.success());
    assert!(nothing_left(&first) && nothing_left(&second));
}

#[test]
fn a_tool_that_hangs_under_the_slot_lock_fails_the_start_at_its_deadline_and_frees_the_lock() {
    let hung = Sandbox::new("tool-deadline");
    let after = Sandbox::new("tool-deadline-after");
    let _cleaned = (Cleaned(&hung), Cleaned(&after));
    let hanging = Wrapped::over_conntrack(
        &PathBuf::from("/var/tmp/velnor-live-conntrack-hanging"),
        "if [ \"$1\" = -D ]; then exec sleep 60; fi",
    );
    let started = Instant::now();
    let output = hung.shell("true");
    let elapsed = started.elapsed();
    drop(hanging);
    assert!(
        !output.status.success(),
        "a start whose conntrack hangs went on: {}",
        text(&output)
    );
    assert!(
        text(&output).contains("did not finish within 30 s"),
        "{}",
        text(&output)
    );
    assert!(
        elapsed > Duration::from_secs(25) && elapsed < Duration::from_secs(50),
        "the start failed after {elapsed:?}"
    );
    assert_eq!(
        succeeded(&after.shell("echo started")).trim(),
        "started",
        "the slot lock stayed held"
    );
    assert!(cleanup(&hung).status.success() && cleanup(&after).status.success());
    assert!(nothing_left(&hung) && nothing_left(&after));
}

#[test]
fn a_flush_that_overruns_its_deadline_keeps_the_record_although_its_stderr_reads_as_no_entries() {
    let job = Sandbox::new("flush-overrun");
    let _cleaned = Cleaned(&job);
    let waiting = job.spawn(&["/bin/sh", "-c", WAITING]);
    assert!(joined(&job), "the job never started");
    let slot = slot_of(&job);
    assert!(!slot.is_empty(), "the job has no slot");
    let overrun = Wrapped::over_conntrack(
        &PathBuf::from("/var/tmp/velnor-live-conntrack-overrun"),
        "if [ \"$1\" = -D ]; then echo 'conntrack: 0 flow entries have been deleted.' >&2; exec sleep 60; fi",
    );
    assert!(std::fs::write(job.work_dir().join("go"), b"").is_ok());
    assert!(ended(waiting), "the job did not end");
    drop(overrun);
    assert!(!has_veth(&slot), "the veth outlived the job");
    assert!(
        root_of(&job).join("slot").exists(),
        "a flush that overran its deadline was read as an empty table and the record of the teardown was removed"
    );
    let repeated = cleanup(&job);
    assert!(repeated.status.success(), "{}", text(&repeated));
    assert!(nothing_left(&job));
}

#[test]
fn a_slot_quarantined_in_this_boot_is_not_the_slot_of_the_next_job() {
    let boot = std::fs::read_to_string(BOOT_ID).unwrap_or_default();
    assert!(
        !boot.trim().is_empty(),
        "the test could not read the boot id"
    );
    let (planted, taken) =
        the_slot_a_job_is_given_over_a_quarantine_of(boot.trim(), "quarantine-this-boot");
    assert!(!taken.is_empty(), "the job has no slot");
    assert_ne!(
        taken, planted,
        "the job was handed the slot whose tool did not exit"
    );
}

#[test]
fn a_slot_quarantined_in_an_earlier_boot_is_the_slot_of_the_next_job() {
    let (planted, taken) = the_slot_a_job_is_given_over_a_quarantine_of(
        "00000000-0000-0000-0000-000000000000",
        "quarantine-earlier-boot",
    );
    assert!(!taken.is_empty(), "the job has no slot");
    assert_eq!(
        taken, planted,
        "a quarantine of an earlier boot still holds its slot"
    );
}
