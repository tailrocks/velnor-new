// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use std::process::Command;

use serde_json::Value;

use super::support::{Sandbox, cleanup, install_runner, text, unstarted};

const JOB: &str = include_str!("../../fixtures/exec/checkout_depth1.json");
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

struct Case(&'static str);

impl Case {
    fn upstream_dir(&self) -> String {
        format!("/var/tmp/velnor-live-up-{}", self.0)
    }

    fn work_dir(&self) -> String {
        format!("/var/tmp/velnor-live-work-{}", self.0)
    }

    fn job_path(&self) -> String {
        format!("/var/lib/velnor/bin/velnor-broker-{}-job.json", self.0)
    }

    fn upstream(&self) -> String {
        let (upstream, work) = (self.upstream_dir(), self.work_dir());
        let _ = std::fs::remove_dir_all(&upstream);
        let _ = std::fs::remove_dir_all(&work);
        let bare = Path::new(&upstream).join("tailrocks/velnor-lab.git");
        assert!(std::fs::create_dir_all(&bare).is_ok());
        assert!(std::fs::create_dir_all(&work).is_ok());
        let work = Path::new(&work);
        git(&bare, &["init", "-q", "--bare", "-b", "main"]);
        git(work, &["init", "-q", "-b", "main"]);
        for (name, body) in [
            ("first.txt", "one\n"),
            ("from-the-broker.txt", "brokered\n"),
        ] {
            assert!(std::fs::write(work.join(name), body).is_ok());
            git(work, &["add", name]);
            git(work, &["commit", "-q", "-m", name]);
        }
        git(work, &["push", "-q", &bare.display().to_string(), "main"]);
        git(work, &["rev-parse", "HEAD"])
    }

    fn facts(&self, sha: &str) -> String {
        let upstream = self.upstream_dir();
        format!(
            r#"{{"repository_id": 42, "repository": "tailrocks/velnor-lab",
"server_url": "file://{upstream}", "default_branch": "main", "sha": "{sha}", "run_id": 1001,
"run_attempt": 1, "event_name": "push", "event": {{"kind": "branch", "branch": "main"}}}}"#
        )
    }

    fn job(&self, sha: &str, depth: &str) -> String {
        let text = JOB
            .replace("@SHA@", sha)
            .replace("@SERVER_URL@", &format!("file://{}", self.upstream_dir()))
            .replace("tailrocks/velnor-new", "tailrocks/velnor-lab")
            .replace(
                "\"k\": \"repository_id\",\n          \"v\": {\n            \"t\": 0,\n            \"s\": \"1\"",
                "\"k\": \"repository_id\",\n          \"v\": {\n            \"t\": 0,\n            \"s\": \"42\"",
            );
        let mut job: Value = serde_json::from_str(&text).expect("the job fixture");
        let inputs = job["Steps"][0]["Inputs"]["map"]
            .as_array_mut()
            .expect("the checkout inputs");
        for entry in inputs {
            if entry["key"]["lit"] == "fetch-depth" {
                entry["value"]["lit"] = Value::from(depth);
            }
        }
        job.to_string()
    }

    fn mirror(&self) -> String {
        let found = unstarted(
            Command::new("find")
                .args([
                    "/var/lib/velnor/git",
                    "-type",
                    "d",
                    "-name",
                    "42.git",
                    "-path",
                ])
                .arg(format!("*velnor-live-up-{}*", self.0))
                .output(),
        );
        let paths = String::from_utf8_lossy(&found.stdout).into_owned();
        assert_eq!(paths.lines().count(), 1, "{paths}");
        paths.trim().to_owned()
    }

    fn checks_out_through_the_broker(&self, depth: &str) {
        let sha = self.upstream();
        let installed = install_runner(&format!("velnor-runner-broker-{}", self.0));
        let job_path = self.job_path();
        assert!(std::fs::write(&job_path, self.job(&sha, depth)).is_ok());
        let sandbox = Sandbox::new(&format!("broker-{}", self.0))
            .with_frames(b"jit", self.facts(&sha).as_bytes());
        let script = format!(
            "\"$0\" exec --job {job_path} --workspace /work/checkout && cat /work/checkout/from-the-broker.txt"
        );
        let output = sandbox.run(&["/bin/sh", "-c", &script, &installed]);
        let _ = std::fs::remove_file(&installed);
        let _ = std::fs::remove_file(&job_path);
        let log = text(&output);
        assert!(output.status.success(), "{log}");
        assert!(log.contains("job succeeded"), "{log}");
        assert!(
            String::from_utf8_lossy(&output.stdout).ends_with("brokered\n"),
            "{log}"
        );
        assert!(cleanup(&sandbox).status.success());
        let mirror = self.mirror();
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
        let writes = Sandbox::new(&format!("broker-{}-read-only", self.0))
            .with_frames(b"jit", self.facts(&sha).as_bytes());
        let output = writes.shell(&format!(
            "touch {mirror}/velnor-probe 2>&1; touch /work/x && echo wrote"
        ));
        let log = String::from_utf8_lossy(&output.stdout).into_owned();
        assert!(log.contains("Read-only file system"), "{log}");
        assert!(log.ends_with("wrote\n"), "{log}");
        assert!(cleanup(&writes).status.success());
        let _ = std::fs::remove_dir_all(self.upstream_dir());
        let _ = std::fs::remove_dir_all(self.work_dir());
    }
}

#[test]
fn actions_checkout_succeeds_through_the_broker() {
    Case("checkout").checks_out_through_the_broker("1");
}

#[test]
fn a_full_history_checkout_succeeds_through_the_broker_as_the_job_user() {
    Case("full").checks_out_through_the_broker("0");
}
