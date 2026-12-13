// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::mirror::{Lease, Limits};
use super::{Broker, FailedStep, Request, Response, TrustedFacts, Window, mirror_path};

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

    fn pull_request_facts(&self, number: u64, sha: &str) -> TrustedFacts {
        TrustedFacts::parse(
            format!(
                r#"{{"repository_id": 1, "repository": "tailrocks/velnor-new",
"server_url": "file://{}", "default_branch": "main", "sha": "{sha}", "run_id": 1,
"run_attempt": 1, "event_name": "pull_request", "event": {{"kind": "pull_request", "number": {number}, "base_branch": "main", "head": "same_repository"}}}}"#,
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

async fn fetch(
    upstream: &Upstream,
    branch: &str,
    sha: &str,
    limits: Limits,
) -> (PathBuf, Vec<String>) {
    let facts = upstream.facts(branch, sha);
    let mirror = mirror_path(&upstream.store(), &facts).expect("mirror path");
    let broker = Broker::new(facts, upstream.store()).with_mirror_limits(limits);
    let reply = broker
        .handle(
            &mut None,
            Request::FetchMirror {
                token: None,
                all_refs: false,
            },
        )
        .await;
    let Response::Done { notices } = reply.response else {
        panic!("{:?}", reply.response);
    };
    (mirror, notices)
}

async fn fetch_pull_request(upstream: &Upstream, number: u64, sha: &str) -> PathBuf {
    let facts = upstream.pull_request_facts(number, sha);
    let mirror = mirror_path(&upstream.store(), &facts).expect("mirror path");
    let broker = Broker::new(facts, upstream.store()).with_mirror_limits(EAGER);
    let reply = broker
        .handle(
            &mut None,
            Request::FetchMirror {
                token: None,
                all_refs: false,
            },
        )
        .await;
    let Response::Done { .. } = reply.response else {
        panic!("{:?}", reply.response);
    };
    mirror
}

#[tokio::test]
async fn earlier_pull_request_refs_do_not_accumulate_in_the_mirror() {
    let upstream = Upstream::new("pullrefs");
    git(&upstream.work(), &["push", "-q", "origin", "main"]);
    let mut mirror = PathBuf::new();
    for number in 1..=3 {
        let sha = upstream.commit_blob(
            &format!("pull-{number}"),
            usize::try_from(number).expect("usize"),
        );
        git(
            &upstream.work(),
            &[
                "push",
                "-q",
                "origin",
                &format!("{sha}:refs/pull/{number}/merge"),
            ],
        );
        mirror = fetch_pull_request(&upstream, number, &sha).await;
    }
    let refs = git(
        &mirror,
        &[
            "--git-dir",
            ".",
            "for-each-ref",
            "--format=%(refname)",
            "refs/pull",
        ],
    );
    assert_eq!(refs, "refs/pull/3/merge");
}

#[tokio::test]
async fn earlier_sha_refs_do_not_accumulate_in_the_mirror() {
    let upstream = Upstream::new("sharefs");
    let first = upstream.commit_blob("reachable-one", 1);
    let (_mirror, _) = fetch(&upstream, "missing-one", &first, EAGER).await;
    let second = upstream.commit_blob("reachable-two", 2);
    let (mirror, _) = fetch(&upstream, "missing-two", &second, EAGER).await;
    let refs = git(
        &mirror,
        &[
            "--git-dir",
            ".",
            "for-each-ref",
            "--format=%(refname)",
            "refs/velnor/sha",
        ],
    );
    assert_eq!(refs, format!("refs/velnor/sha/{second}"));
}

async fn assert_replaced_mirror(mirror: &Path, tip: &str) {
    let metadata = tokio::fs::symlink_metadata(mirror)
        .await
        .expect("mirror metadata");
    assert!(metadata.is_dir());
    assert!(!metadata.file_type().is_symlink());
    assert!(present(mirror, tip));
    for name in ["config", "objects", "refs"] {
        assert!(
            tokio::fs::symlink_metadata(mirror.join(name)).await.is_ok(),
            "{name}"
        );
    }
}

fn plant(mirror: &Path) -> String {
    let planted = Command::new("sh")
        .arg("-c")
        .arg("echo planted | git --git-dir \"$0\" hash-object -w --stdin")
        .arg(mirror)
        .output()
        .expect("plant");
    let planted = String::from_utf8_lossy(&planted.stdout).trim().to_owned();
    assert!(present(mirror, &planted));
    planted
}

const TINY: Limits = Limits {
    loose_objects: 6700,
    packs: 50,
    quota_bytes: 1,
    prune_expiry: "1.day.ago",
};

const EAGER: Limits = Limits {
    loose_objects: 0,
    packs: 0,
    quota_bytes: u64::MAX,
    prune_expiry: "now",
};

#[tokio::test]
async fn a_symlinked_mirror_root_is_replaced_and_its_target_is_left_alone() {
    let upstream = Upstream::new("symlink-root");
    let tip = upstream.commit_blob("feature", 0);
    let facts = upstream.facts("feature", &tip);
    let mirror = mirror_path(&upstream.store(), &facts).expect("mirror path");
    std::fs::create_dir_all(mirror.parent().expect("mirror parent")).expect("create mirror parent");
    let target = upstream.root.join("target");
    std::fs::create_dir(&target).expect("create target");
    let unrelated = target.join("outside-allowlist");
    std::fs::write(&unrelated, "keep").expect("write unrelated file");
    symlink(&target, &mirror).expect("symlink mirror root");

    fetch(&upstream, "feature", &tip, Limits::default()).await;

    assert_eq!(
        std::fs::read(&unrelated).expect("read target file"),
        b"keep"
    );
    assert_replaced_mirror(&mirror, &tip).await;
}

#[tokio::test]
async fn a_mirror_root_that_is_a_regular_file_is_replaced_by_a_directory() {
    let upstream = Upstream::new("file-root");
    let tip = upstream.commit_blob("feature", 0);
    let facts = upstream.facts("feature", &tip);
    let mirror = mirror_path(&upstream.store(), &facts).expect("mirror path");
    std::fs::create_dir_all(mirror.parent().expect("mirror parent")).expect("create mirror parent");
    std::fs::write(&mirror, "not a directory").expect("write mirror file");

    fetch(&upstream, "feature", &tip, Limits::default()).await;

    assert_replaced_mirror(&mirror, &tip).await;
}

#[tokio::test]
async fn deleted_branch_objects_are_pruned() {
    let upstream = Upstream::new("prune");
    let first = upstream.commit_blob("feature", 4 * 1024 * 1024);
    let mirror = fetch(&upstream, "feature", &first, EAGER).await.0;
    let blob = git(&upstream.work(), &["rev-parse", &format!("{first}:big")]);
    assert!(present(&mirror, &blob));
    git(
        &upstream.work(),
        &["push", "-q", "origin", ":refs/heads/feature"],
    );
    let second = upstream.commit_blob("feature", 0);
    let mirror = fetch(&upstream, "feature", &second, EAGER).await.0;
    assert!(present(&mirror, &second));
    assert!(!present(&mirror, &blob), "the blob outlived its branch");
}

#[tokio::test]
async fn mirror_over_quota_is_recreated() {
    let upstream = Upstream::new("quota");
    let tip = upstream.commit_blob("feature", 1024);
    let (mirror, _) = fetch(&upstream, "feature", &tip, Limits::default()).await;
    let planted = plant(&mirror);
    let (mirror, _) = fetch(&upstream, "feature", &tip, TINY).await;
    assert!(present(&mirror, &tip));
    assert!(!present(&mirror, &planted), "the mirror was kept");
}

#[tokio::test]
async fn a_running_jobs_mirror_survives_a_quota_fetch() {
    let upstream = Upstream::new("lease");
    let tip = upstream.commit_blob("feature", 1024);
    let (mirror, _) = fetch(&upstream, "feature", &tip, Limits::default()).await;
    let planted = plant(&mirror);
    let lease = Lease::shared(&mirror).await.expect("lease");
    let (mirror, _) = fetch(&upstream, "feature", &tip, TINY).await;
    assert!(present(&mirror, &planted), "evicted under a running job");
    drop(lease);
    let (mirror, _) = fetch(&upstream, "feature", &tip, TINY).await;
    assert!(present(&mirror, &tip));
    assert!(!present(&mirror, &planted), "never evicted after the job");
}

#[tokio::test]
async fn an_eviction_that_cannot_finish_deleting_leaves_the_live_path_whole() {
    use std::os::unix::fs::PermissionsExt;
    let upstream = Upstream::new("trash");
    let tip = upstream.commit_blob("feature", 1024);
    let (mirror, _) = fetch(&upstream, "feature", &tip, Limits::default()).await;
    let stuck = mirror.join("objects/ab");
    std::fs::create_dir_all(&stuck).expect("fan-out");
    std::fs::write(stuck.join("c".repeat(38)), "x").expect("object");
    std::fs::set_permissions(&stuck, std::fs::Permissions::from_mode(0o500)).expect("lock");
    let restore = || {
        std::fs::set_permissions(&stuck, std::fs::Permissions::from_mode(0o700)).expect("unlock");
    };
    if std::fs::write(stuck.join("probe"), "x").is_ok() {
        restore();
        return;
    }
    let (mirror, _) = fetch(&upstream, "feature", &tip, TINY).await;
    let leftovers = |parent: &Path| {
        std::fs::read_dir(parent)
            .expect("list")
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().contains(".trash-"))
            .count()
    };
    let parent = mirror.parent().expect("parent").to_owned();
    let stranded = leftovers(&parent);
    for entry in std::fs::read_dir(&parent).expect("list").flatten() {
        let name = entry.file_name();
        if name.to_string_lossy().contains(".trash-") {
            let locked = entry.path().join("objects/ab");
            let _ = std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o700));
        }
    }
    assert!(present(&mirror, &tip), "the live mirror is not whole");
    assert_eq!(stranded, 1, "the half-deleted tree was not set aside");
    let (mirror, _) = fetch(&upstream, "feature", &tip, Limits::default()).await;
    assert!(present(&mirror, &tip));
    assert_eq!(leftovers(&parent), 0, "the next fetch left the trash");
}

#[tokio::test]
async fn a_repair_runs_the_maintenance() {
    let upstream = Upstream::new("repair");
    let tip = upstream.commit_blob("feature", 1024);
    let (mirror, _) = fetch(&upstream, "feature", &tip, Limits::default()).await;
    let planted = plant(&mirror);
    let broker =
        Broker::new(upstream.facts("feature", &tip), upstream.store()).with_mirror_limits(EAGER);
    let reply = broker
        .handle(
            &mut None,
            Request::RepairMirror {
                token: None,
                window: Window::COMMIT,
                failed: FailedStep::Other,
                all_refs: false,
            },
        )
        .await;
    assert!(matches!(
        reply.response,
        Response::Sound | Response::Done { .. }
    ));
    assert!(!present(&mirror, &planted), "the repair skipped the gc");
}

fn is_kept_over_quota(notices: &[String]) -> bool {
    notices.iter().any(|notice| notice.contains("byte quota"))
}

#[tokio::test]
async fn a_mirror_still_over_quota_after_a_fresh_fetch_is_kept() {
    let upstream = Upstream::new("fresh");
    let tip = upstream.commit_blob("feature", 1024);
    fetch(&upstream, "feature", &tip, TINY).await;
    let (_, notices) = fetch(&upstream, "feature", &tip, TINY).await;
    assert!(is_kept_over_quota(&notices), "wiped again: {notices:?}");
}

#[tokio::test]
async fn growth_after_a_fresh_fetch_is_evicted_again() {
    let upstream = Upstream::new("grown");
    let first = upstream.commit_blob("feature", 1024);
    fetch(&upstream, "feature", &first, TINY).await;
    let second = upstream.commit_blob("other", 4 * 1024 * 1024);
    let (mirror, notices) = fetch(&upstream, "other", &second, TINY).await;
    assert!(present(&mirror, &second));
    assert!(
        !is_kept_over_quota(&notices),
        "grown mirror kept: {notices:?}"
    );
    assert!(!present(&mirror, &first), "the old contents survived");
}

#[tokio::test]
async fn a_running_jobs_objects_survive_garbage_collection() {
    let upstream = Upstream::new("gclease");
    let tip = upstream.commit_blob("feature", 1024);
    let (mirror, _) = fetch(&upstream, "feature", &tip, Limits::default()).await;
    let planted = plant(&mirror);
    let lease = Lease::shared(&mirror).await.expect("lease");
    fetch(&upstream, "feature", &tip, EAGER).await;
    assert!(present(&mirror, &planted), "gc pruned under a running job");
    drop(lease);
    fetch(&upstream, "feature", &tip, EAGER).await;
    assert!(!present(&mirror, &planted), "gc never pruned afterwards");
}

#[tokio::test]
async fn a_mirror_bound_to_a_job_survives_the_jobs_own_quota_fetch_and_its_lease_ends_with_the_broker()
 {
    let upstream = Upstream::new("bound");
    let tip = upstream.commit_blob("feature", 1024);
    let (mirror, _) = fetch(&upstream, "feature", &tip, Limits::default()).await;
    let planted = plant(&mirror);
    let facts = upstream.facts("feature", &tip);
    let broker = Broker::new(facts, upstream.store()).with_mirror_limits(TINY);
    assert_eq!(
        broker.read_only_dirs().expect("bind").first(),
        Some(&mirror)
    );
    let reply = broker
        .handle(
            &mut None,
            Request::FetchMirror {
                token: None,
                all_refs: false,
            },
        )
        .await;
    assert!(
        matches!(reply.response, Response::Done { .. }),
        "{:?}",
        reply.response
    );
    assert!(present(&mirror, &planted), "evicted under its own job");
    drop(broker);
    let (mirror, _) = fetch(&upstream, "feature", &tip, TINY).await;
    assert!(!present(&mirror, &planted), "never evicted after the job");
}
