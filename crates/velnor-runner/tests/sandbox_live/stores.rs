// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::process::Child;

use super::support::{
    Sandbox, TRUSTED, cleanup, failed, run_dir, succeeded, text, unstarted, wait_until,
};

const SERVER: &str = "/var/lib/velnor/git/https%3A%2F%2Fgithub.com";
pub(super) const MIRROR: &str =
    "/var/lib/velnor/git/https%3A%2F%2Fgithub.com/tailrocks/velnor-lab/42.git";

pub(super) fn plant(path: &str) {
    let directory = Path::new(path);
    assert!(std::fs::create_dir_all(directory).is_ok());
    assert!(std::fs::write(directory.join("HEAD"), "ref: refs/heads/main\n").is_ok());
}

#[test]
fn a_job_reads_only_the_mirror_it_was_given_and_cannot_write_it() {
    plant(MIRROR);
    plant(&format!("{SERVER}/tailrocks/other/2.git"));
    let sandbox = Sandbox::new("mirror").with_jit("jit");
    let read = succeeded(&sandbox.shell(&format!("cat {MIRROR}/HEAD")));
    assert_eq!(read, "ref: refs/heads/main\n");
    let write = failed(&sandbox.shell(&format!("touch {MIRROR}/x 2>&1")));
    assert!(write.contains("Read-only file system"), "{write}");
    let sibling = failed(&sandbox.shell(&format!("ls {SERVER}/tailrocks/other 2>&1")));
    assert!(sibling.contains("No such file or directory"), "{sibling}");
    let listing = succeeded(&sandbox.shell(&format!("ls {SERVER}/tailrocks")));
    assert_eq!(listing.trim(), "velnor-lab", "{listing}");
    let _ = std::fs::remove_dir_all(SERVER);
}

#[test]
fn step_user_cannot_write_host_stores() {
    assert!(std::fs::create_dir_all(format!("{MIRROR}/hooks")).is_ok());
    assert!(std::fs::write(format!("{MIRROR}/config"), "[core]\n").is_ok());
    let sandbox = Sandbox::new("stores-read-only").with_jit("jit");
    let log = succeeded(&sandbox.shell(&format!(
        "touch /var/lib/velnor/cache/x 2>&1; touch {MIRROR}/hooks/x 2>&1; touch {MIRROR}/config 2>&1; touch /work/x && echo wrote"
    )));
    assert_eq!(log.matches("Read-only file system").count(), 3, "{log}");
    assert!(log.ends_with("wrote\n"), "{log}");
    let _ = std::fs::remove_dir_all(SERVER);
}

#[test]
fn a_fork_pull_request_job_has_no_git_and_no_cache_mount() {
    plant(MIRROR);
    let fork = TRUSTED.replace("same_repository", "fork");
    let sandbox = Sandbox::new("stores-fork").with_frames(b"jit", fork.as_bytes());
    let log = succeeded(
        &sandbox.shell("ls /var/lib/velnor/git 2>&1; ls /var/lib/velnor/cache 2>&1; echo end"),
    );
    assert_eq!(log.matches("No such file or directory").count(), 2, "{log}");
    assert!(log.ends_with("end\n"), "{log}");
    let _ = std::fs::remove_dir_all(SERVER);
}

#[test]
fn a_step_cannot_create_anything_under_var_lib_velnor() {
    plant(MIRROR);
    let sandbox = Sandbox::new("stores-probe").with_jit("jit");
    let log = succeeded(&sandbox.shell(
        "for d in $(find /var/lib/velnor -type d); do touch $d/velnor-probe 2>/dev/null && echo \"wrote $d\"; done; echo end",
    ));
    assert_eq!(log, "end\n");
    let _ = std::fs::remove_dir_all(SERVER);
}

#[test]
fn the_jit_reaches_the_command_once_through_a_pipe_and_leaves_no_file() {
    let sandbox = Sandbox::new("jit").with_jit("jit-secret\n");
    let read = succeeded(&sandbox.run(&["/bin/cat"]));
    assert_eq!(read, "jit-secret\n");
    let again = succeeded(&sandbox.shell("cat; cat /proc/$$/fd/0 2>/dev/null; echo end"));
    assert_eq!(
        again, "jit-secret\nend\n",
        "a second read found the JIT again"
    );
    let descriptors = succeeded(&sandbox.bash(
        "eval \"exec $VELNOR_SANDBOX_STARTED_FD>&- $VELNOR_BROKER_FD>&-\"; ls /proc/self/fd | sort -n | tr '\\n' ' '",
    ));
    assert_eq!(descriptors.trim(), "0 1 2 3", "{descriptors}");
    let init = succeeded(&sandbox.shell(
        "cat /proc/1/fd/0 2>&1; cat /proc/1/environ 2>&1; cat /proc/1/cmdline | tr '\\0' ' '",
    ));
    assert!(!init.contains("jit-secret"), "{init}");
    assert!(
        !std::path::Path::new("/run/velnor-live-jit").exists(),
        "a JIT file exists"
    );
}

#[test]
fn a_frame_larger_than_64_kib_or_empty_is_refused_before_anything_starts() {
    let largest = "x".repeat(64 * 1024);
    let fits = Sandbox::new("jit-fits").with_jit(&largest);
    assert!(fits.run(&["/bin/true"]).status.success());
    for (name, jit, trusted) in [
        ("jit-large", "x".repeat(64 * 1024 + 1), TRUSTED.to_owned()),
        ("trusted-large", "jit".to_owned(), "x".repeat(64 * 1024 + 1)),
        ("jit-empty", String::new(), TRUSTED.to_owned()),
    ] {
        let sandbox = Sandbox::new(name).with_frames(jit.as_bytes(), trusted.as_bytes());
        let refusal = failed(&sandbox.run(&["/bin/true"]));
        assert!(
            refusal.contains("empty or larger than"),
            "{name}: {refusal}"
        );
        assert!(!sandbox.work_dir().exists(), "{name}");
    }
}

#[test]
fn trusted_facts_land_in_a_root_only_tmpfs_file_the_job_cannot_reach_and_a_broken_frame_starts_nothing()
 {
    let sandbox = Sandbox::new("trusted").with_jit("jit");
    let mut child = sandbox.spawn(&["/bin/sleep", "608"]);
    let file = run_dir(&sandbox).join("trusted.json");
    assert!(
        wait_until(|| file.exists()),
        "the trusted facts were never written"
    );
    let metadata = std::fs::metadata(&file).expect("the trusted facts file");
    assert_eq!(metadata.mode() & 0o7777, 0o600);
    assert_eq!(metadata.uid(), 0);
    assert_eq!(
        std::fs::read_to_string(&file).ok().as_deref(),
        Some(TRUSTED)
    );
    let filesystem = unstarted(
        std::process::Command::new("stat")
            .args(["-f", "-c", "%T"])
            .arg(&file)
            .output(),
    );
    assert_eq!(String::from_utf8_lossy(&filesystem.stdout).trim(), "tmpfs");
    let _ = child.as_mut().map(Child::kill);
    let _ = child.as_mut().map(Child::wait);
    assert!(cleanup(&sandbox).status.success());
    assert!(!run_dir(&sandbox).exists());

    let described = sandbox.run(&["/bin/true"]);
    assert!(
        text(&described)
            .contains("repository tailrocks/velnor-lab(42) sha 0123456789ab event pull_request"),
        "{}",
        text(&described)
    );
    assert!(!run_dir(&sandbox).exists(), "the run dir outlived the job");
    let broken = Sandbox::new("trusted-broken").with_frames(b"jit", b"{\"repository\": 1}");
    let refused = failed(&broken.run(&["/bin/true"]));
    assert!(refused.contains("trusted facts"), "{refused}");
    assert!(!broken.work_dir().exists());
    assert!(!run_dir(&broken).exists());
}

#[test]
fn the_job_cannot_see_the_run_directory_of_the_trusted_facts() {
    let sandbox = Sandbox::new("run-hidden").with_jit("jit");
    let seen = succeeded(&sandbox.shell("ls /run; ls /run/velnor 2>&1; echo end"));
    assert_eq!(
        seen,
        "ls: cannot access '/run/velnor': No such file or directory\nend\n"
    );
}
