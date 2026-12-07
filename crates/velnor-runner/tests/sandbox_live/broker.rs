// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use std::process::Command;

use super::support::{Sandbox, cleanup, install_runner, text, unstarted};

const JOB: &str = include_str!("../../fixtures/exec/checkout_depth1.json");
const JOB_PATH: &str = "/var/lib/velnor/bin/velnor-broker-checkout-job.json";
const UPSTREAM: &str = "/var/tmp/velnor-live-up";
const WORK: &str = "/var/tmp/velnor-live-work";
const GIT: [&str; 6] = [
    "-c",
    "user.name=live",
    "-c",
    "user.email=live@example.com",
    "-c",
    "commit.gpgsign=false",
];

fn git(directory: &Path, arguments: &[&str]) -> String {
    let output = unstarted(
        Command::new("git")
            .args(GIT)
            .args(arguments)
            .current_dir(directory)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .output(),
    );
    assert!(
        output.status.success(),
        "git {arguments:?}: {}",
        text(&output)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

fn upstream() -> String {
    let _ = std::fs::remove_dir_all(UPSTREAM);
    let _ = std::fs::remove_dir_all(WORK);
    let bare = Path::new(UPSTREAM).join("tailrocks/velnor-lab.git");
    assert!(std::fs::create_dir_all(&bare).is_ok());
    assert!(std::fs::create_dir_all(WORK).is_ok());
    git(&bare, &["init", "-q", "--bare", "-b", "main"]);
    git(Path::new(WORK), &["init", "-q", "-b", "main"]);
    assert!(std::fs::write(Path::new(WORK).join("from-the-broker.txt"), "brokered\n").is_ok());
    git(Path::new(WORK), &["add", "from-the-broker.txt"]);
    git(Path::new(WORK), &["commit", "-q", "-m", "first"]);
    git(
        Path::new(WORK),
        &["push", "-q", &bare.display().to_string(), "main"],
    );
    git(Path::new(WORK), &["rev-parse", "HEAD"])
}

fn facts(sha: &str) -> String {
    format!(
        r#"{{"repository_id": 42, "repository": "tailrocks/velnor-lab",
"server_url": "file://{UPSTREAM}", "default_branch": "main", "sha": "{sha}", "run_id": 1001,
"run_attempt": 1, "event_name": "push", "event": {{"kind": "branch", "branch": "main"}}}}"#
    )
}

fn job(sha: &str) -> String {
    JOB.replace("@SHA@", sha)
        .replace("@SERVER_URL@", &format!("file://{UPSTREAM}"))
        .replace("tailrocks/velnor-new", "tailrocks/velnor-lab")
        .replace(
            "\"k\": \"repository_id\",\n          \"v\": {\n            \"t\": 0,\n            \"s\": \"1\"",
            "\"k\": \"repository_id\",\n          \"v\": {\n            \"t\": 0,\n            \"s\": \"42\"",
        )
}

fn mirror_of_the_job() -> String {
    let found = unstarted(
        Command::new("find")
            .args([
                "/var/lib/velnor/git",
                "-type",
                "d",
                "-name",
                "42.git",
                "-path",
                "*velnor-lab*",
            ])
            .output(),
    );
    let paths = String::from_utf8_lossy(&found.stdout).into_owned();
    assert_eq!(paths.lines().count(), 1, "{paths}");
    paths.trim().to_owned()
}

#[test]
fn actions_checkout_succeeds_through_the_broker() {
    let sha = upstream();
    let installed = install_runner("velnor-runner-broker-checkout");
    assert!(std::fs::write(JOB_PATH, job(&sha)).is_ok());
    let sandbox = Sandbox::new("broker-checkout").with_frames(b"jit", facts(&sha).as_bytes());
    let output = sandbox.run(&[
        &installed,
        "exec",
        "--job",
        JOB_PATH,
        "--workspace",
        "/work/checkout",
    ]);
    let _ = std::fs::remove_file(&installed);
    let _ = std::fs::remove_file(JOB_PATH);
    let log = text(&output);
    assert!(output.status.success(), "{log}");
    assert!(log.contains("job succeeded"), "{log}");
    let checked_out = sandbox.work_dir().join("checkout/from-the-broker.txt");
    assert_eq!(
        std::fs::read_to_string(&checked_out).ok().as_deref(),
        Some("brokered\n"),
        "{}",
        checked_out.display()
    );
    assert!(cleanup(&sandbox).status.success());
    let mirror = mirror_of_the_job();
    git(
        Path::new("/"),
        &[
            "--git-dir",
            &mirror,
            "cat-file",
            "-e",
            &format!("{sha}^{{commit}}"),
        ],
    );
    let writes =
        Sandbox::new("broker-checkout-read-only").with_frames(b"jit", facts(&sha).as_bytes());
    let log = text(&writes.shell(&format!(
        "touch {mirror}/velnor-probe 2>&1; touch /work/x && echo wrote"
    )));
    assert!(log.contains("Read-only file system"), "{log}");
    assert!(log.ends_with("wrote\n"), "{log}");
    assert!(cleanup(&writes).status.success());
    let _ = std::fs::remove_dir_all(UPSTREAM);
    let _ = std::fs::remove_dir_all(WORK);
}
