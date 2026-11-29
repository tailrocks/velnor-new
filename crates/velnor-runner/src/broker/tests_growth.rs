// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};
use std::process::Command;

use super::mirror::Limits;
use super::{Broker, Request, Response, TrustedFacts, mirror_path};

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.com",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .output()
        .expect("run git");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn present(mirror: &Path, id: &str) -> bool {
    Command::new("git")
        .args(["--git-dir"])
        .arg(mirror)
        .args(["cat-file", "-e", id])
        .status()
        .expect("run git")
        .success()
}

struct Upstream {
    root: PathBuf,
}

impl Upstream {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("velnor-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let bare = root.join("up/tailrocks/velnor-new.git");
        std::fs::create_dir_all(&bare).expect("bare dir");
        git(&bare, &["init", "-q", "--bare", "-b", "main"]);
        let work = root.join("work");
        std::fs::create_dir_all(&work).expect("work dir");
        git(&work, &["init", "-q", "-b", "main"]);
        std::fs::write(work.join("base"), "base").expect("write");
        git(&work, &["add", "."]);
        git(&work, &["commit", "-q", "-m", "base"]);
        git(
            &work,
            &["remote", "add", "origin", bare.to_str().expect("utf-8")],
        );
        Self { root }
    }

    fn work(&self) -> PathBuf {
        self.root.join("work")
    }

    fn commit_blob(&self, branch: &str, bytes: usize) -> String {
        let work = self.work();
        git(&work, &["checkout", "-q", "-B", branch, "main"]);
        let blob: Vec<u8> = (0..bytes)
            .map(|index| index.wrapping_mul(2_654_435_761).to_le_bytes()[1])
            .collect();
        std::fs::write(work.join("big"), blob).expect("write");
        git(&work, &["add", "."]);
        git(&work, &["commit", "-q", "-m", "big"]);
        git(&work, &["push", "-q", "--force", "origin", branch]);
        git(&work, &["rev-parse", "HEAD"])
    }

    fn facts(&self, branch: &str, sha: &str) -> TrustedFacts {
        TrustedFacts::parse(
            format!(
                r#"{{"repository_id": 1, "repository": "tailrocks/velnor-new",
"server_url": "file://{}", "default_branch": "main", "sha": "{sha}", "run_id": 1,
"run_attempt": 1, "event_name": "push", "event": {{"kind": "branch", "branch": "{branch}"}}}}"#,
                self.root.join("up").display()
            )
            .as_bytes(),
        )
        .expect("facts")
    }

    fn store(&self) -> PathBuf {
        self.root.join("store")
    }
}

impl Drop for Upstream {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

async fn fetch(upstream: &Upstream, branch: &str, sha: &str, limits: Limits) -> PathBuf {
    let facts = upstream.facts(branch, sha);
    let mirror = mirror_path(&upstream.store(), &facts).expect("mirror path");
    let broker = Broker::new(facts, upstream.store()).with_mirror_limits(limits);
    let reply = broker
        .handle(&mut None, Request::FetchMirror { token: None })
        .await;
    assert!(
        matches!(reply.response, Response::Done { .. }),
        "{:?}",
        reply.response
    );
    mirror
}

const EAGER: Limits = Limits {
    loose_objects: 0,
    packs: 0,
    quota_bytes: u64::MAX,
    prune_expiry: "now",
};

#[tokio::test]
async fn deleted_branch_objects_are_pruned() {
    let upstream = Upstream::new("prune");
    let first = upstream.commit_blob("feature", 4 * 1024 * 1024);
    let mirror = fetch(&upstream, "feature", &first, EAGER).await;
    let blob = git(&upstream.work(), &["rev-parse", &format!("{first}:big")]);
    assert!(present(&mirror, &blob));
    git(
        &upstream.work(),
        &["push", "-q", "origin", ":refs/heads/feature"],
    );
    let second = upstream.commit_blob("feature", 0);
    let mirror = fetch(&upstream, "feature", &second, EAGER).await;
    assert!(present(&mirror, &second));
    assert!(!present(&mirror, &blob), "the blob outlived its branch");
}

#[tokio::test]
async fn mirror_over_quota_is_recreated() {
    let upstream = Upstream::new("quota");
    let tip = upstream.commit_blob("feature", 1024);
    let tiny = Limits {
        quota_bytes: 1,
        ..Limits::default()
    };
    let mirror = fetch(&upstream, "feature", &tip, tiny).await;
    let planted = Command::new("sh")
        .arg("-c")
        .arg("echo planted | git --git-dir \"$0\" hash-object -w --stdin")
        .arg(&mirror)
        .output()
        .expect("plant");
    let planted = String::from_utf8_lossy(&planted.stdout).trim().to_owned();
    assert!(present(&mirror, &planted));
    let mirror = fetch(&upstream, "feature", &tip, tiny).await;
    assert!(present(&mirror, &tip));
    assert!(!present(&mirror, &planted), "the mirror was kept");
}
