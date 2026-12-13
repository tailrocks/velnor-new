// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::io::Write;
use std::net::TcpListener;
use std::os::unix::fs::symlink;
use std::process::Command;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use super::harness::{BOT_LOGIN, ProposeHarness, TAP_REPO, taskrock_formula};
use super::server::PullRecord;
use crate::homebrew_update::world::{TASKROCK_IDENTITY, document, platforms};

fn two_formula_config() -> String {
    let other_identity = "name = \"other\"\nsource = \"tailrocks/other\"\nsigner = \".github/workflows/release.yml\"\ntag = \"v{{ version }}\"\n";
    let mut cfg = document(TASKROCK_IDENTITY, &platforms("taskrock"));
    let second = document(other_identity, &platforms("other"));
    let second_table = second
        .split_once("[[formula]]")
        .map_or_else(String::new, |(_, tail)| format!("\n[[formula]]{tail}"));
    cfg.push_str(&second_table);
    cfg
}

#[test]
fn refusals_for_unsafe_candidate_paths_including_trailing_slash_symlinks_and_parent_dir() {
    let harness = ProposeHarness::new("candidate-refusals");
    harness.write_candidate("taskrock", &taskrock_formula("0.4.1"));

    fs::write(harness.candidate.join("README.md"), "oops\n")
        .unwrap_or_else(|e| unreachable!("{e}"));
    let bad_file = harness.run();
    assert!(!bad_file.status.success());
    assert!(String::from_utf8_lossy(&bad_file.stderr).contains("unexpected candidate README.md"));
    let _ = fs::remove_file(harness.candidate.join("README.md"));

    let _ = fs::remove_file(harness.candidate.join("Formula/taskrock.rb"));
    symlink("/etc/passwd", harness.candidate.join("Formula/taskrock.rb"))
        .unwrap_or_else(|e| unreachable!("{e}"));
    let bad_sym = harness.run();
    assert!(!bad_sym.status.success());
    assert!(
        String::from_utf8_lossy(&bad_sym.stderr)
            .contains("unexpected candidate Formula/taskrock.rb")
    );
    let _ = fs::remove_file(harness.candidate.join("Formula/taskrock.rb"));

    let real_outside = harness.checkout.root().join("real-outside");
    fs::create_dir_all(real_outside.join("Formula")).unwrap_or_else(|e| unreachable!("{e}"));
    fs::write(
        real_outside.join("Formula/taskrock.rb"),
        taskrock_formula("0.4.1"),
    )
    .unwrap_or_else(|e| unreachable!("{e}"));
    symlink(&real_outside, harness.checkout.root().join("cand-link"))
        .unwrap_or_else(|e| unreachable!("{e}"));

    let trailing_slash =
        harness.run_with(&["homebrew", "propose", "--candidate-dir", "cand-link/"]);
    assert!(!trailing_slash.status.success());
    assert!(
        String::from_utf8_lossy(&trailing_slash.stderr).contains("cannot read"),
        "stderr: {}",
        String::from_utf8_lossy(&trailing_slash.stderr)
    );

    let parent_escape =
        harness.run_with(&["homebrew", "propose", "--candidate-dir", "../cand-link"]);
    assert!(!parent_escape.status.success());
    assert!(String::from_utf8_lossy(&parent_escape.stderr).contains("must not contain '..'"));
}

#[test]
fn refusals_for_snapshot_drift_and_tip_downgrade() {
    let harness = ProposeHarness::new("drift-and-downgrade");
    harness.write_candidate("taskrock", &taskrock_formula("0.4.1"));

    let tip_repo_dir = harness.checkout.root().join(".tmp-pusher");
    let clone = Command::new("git")
        .args([
            "clone",
            "--quiet",
            &harness.bare_repo.to_string_lossy(),
            &tip_repo_dir.to_string_lossy(),
        ])
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(clone.status.success());
    fs::write(
        tip_repo_dir.join(".velnor/homebrew.toml"),
        "invalid = true\n",
    )
    .unwrap_or_else(|e| unreachable!("{e}"));
    let _ = Command::new("git")
        .arg("-C")
        .arg(&tip_repo_dir)
        .args([
            "-c",
            "user.name=other",
            "-c",
            "user.email=other@example.com",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-am",
            "drift",
        ])
        .output();
    let _ = Command::new("git")
        .arg("-C")
        .arg(&tip_repo_dir)
        .args(["push", "--quiet", "origin", "main"])
        .output();
    let _ = fs::remove_dir_all(&tip_repo_dir);

    let drifted = harness.run();
    assert!(!drifted.status.success());
    assert!(
        String::from_utf8_lossy(&drifted.stderr)
            .contains("tap config or workflow changed; start a new update")
    );

    harness
        .checkout
        .git(&["pull", "--ff-only", "--quiet", "origin", "main"]);
    harness.checkout.write(
        ".velnor/homebrew.toml",
        &document(TASKROCK_IDENTITY, &platforms("taskrock")),
    );
    harness
        .checkout
        .write("Formula/taskrock.rb", &taskrock_formula("0.4.2"));
    harness.checkout.commit();
    harness.checkout.git(&["push", "--quiet", "origin", "main"]);

    let downgrade = harness.run();
    assert!(!downgrade.status.success());
    assert!(
        String::from_utf8_lossy(&downgrade.stderr)
            .contains("a newer or different taskrock is already proposed or merged")
    );
}

#[test]
fn file_remote_skips_extraheader_and_multi_formula_isolates_failures() {
    let mut harness = ProposeHarness::new("file-and-multi");
    harness
        .checkout
        .write(".velnor/homebrew.toml", &two_formula_config());
    harness.checkout.write(
        "Formula/other.rb",
        &taskrock_formula("0.5.0")
            .replace("taskrock", "other")
            .replace("Taskrock", "Other"),
    );
    harness.checkout.commit();
    harness.checkout.git(&["push", "--quiet", "origin", "main"]);

    harness.server_url = format!("file://{}", harness.remote_root.display());
    harness.write_candidate("taskrock", &taskrock_formula("0.4.1"));
    harness.write_candidate(
        "other",
        &taskrock_formula("0.4.0")
            .replace("taskrock", "other")
            .replace("Taskrock", "Other"),
    );

    let out = harness.run();
    assert!(!out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stdout.contains("taskrock: proposed 0.4.1"),
        "stdout: {stdout}"
    );
    assert!(
        stderr.contains("other: a newer or different other is already proposed or merged"),
        "stderr: {stderr}"
    );
    let shim_log = fs::read_to_string(&harness.shim_log).unwrap_or_default();
    assert!(!shim_log.contains("git_config_key_0:http."));
    assert!(shim_log.contains("git_config_count:unset"));
}

#[test]
fn refusals_for_api_redirects_and_graphql_origin() {
    let harness = ProposeHarness::new("security-refusals");
    harness.write_candidate("taskrock", &taskrock_formula("0.4.1"));

    let target_listener = TcpListener::bind("127.0.0.1:0").unwrap_or_else(|e| unreachable!("{e}"));
    let target_port = target_listener
        .local_addr()
        .unwrap_or_else(|e| unreachable!("{e}"))
        .port();
    let hit_target = Arc::new(Mutex::new(false));
    let hit_clone = Arc::clone(&hit_target);
    thread::spawn(move || {
        for stream in target_listener.incoming().flatten() {
            *hit_clone.lock().unwrap_or_else(PoisonError::into_inner) = true;
            let mut stream = stream;
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\n{}");
        }
    });

    {
        let mut st = harness
            .server
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        st.redirect_target = Some(format!("http://127.0.0.1:{target_port}/steal"));
    }
    let redirected = harness.run();
    assert!(!redirected.status.success());
    assert!(!*hit_target.lock().unwrap_or_else(PoisonError::into_inner));

    let mut bad_gql = ProposeHarness::new("bad-gql");
    bad_gql.write_candidate("taskrock", &taskrock_formula("0.4.1"));
    for bad in [
        "http://127.0.0.2:9999/graphql",
        "https://user@github.example.test/graphql",
        &format!("{}/graphql?x=1", bad_gql.server.api),
    ] {
        bad_gql.env_overrides = vec![("GITHUB_GRAPHQL_URL".to_owned(), bad.to_owned())];
        let out = bad_gql.run();
        assert!(!out.status.success(), "{bad}");
        assert!(String::from_utf8_lossy(&out.stderr).contains("GITHUB_GRAPHQL_URL"));
    }
}

#[test]
fn refusals_for_tampered_remote_fork_pr_and_unmerged_pr() {
    let bad_commit = ProposeHarness::new("tampered-remote-commit");
    bad_commit.write_candidate("taskrock", &taskrock_formula("0.4.1"));
    let tampered_sha = bad_commit.seed_remote_commit_as(
        "refs/heads/velnor/formula/taskrock",
        &[("Formula/taskrock.rb", &taskrock_formula("0.4.0"))],
        "taskrock 0.4.0\n\nSigned-off-by: someone <someone@example.com>\n",
        "someone",
        "someone@example.com",
    );
    let out_tampered = bad_commit.run();
    assert!(!out_tampered.status.success());
    assert_eq!(
        bad_commit
            .bare_ref("refs/heads/velnor/formula/taskrock")
            .as_deref(),
        Some(tampered_sha.as_str())
    );

    let fork_pr = ProposeHarness::new("fork-pr-refusal");
    fork_pr.write_candidate("taskrock", &taskrock_formula("0.4.1"));
    let old_sha = fork_pr.seed_remote_proposal_commit(
        "refs/heads/velnor/formula/taskrock",
        "Formula/taskrock.rb",
        &taskrock_formula("0.4.0"),
        "0.4.0",
    );
    {
        let mut st = fork_pr
            .server
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        st.pulls.push(PullRecord {
            number: 99,
            id: "PR_99".to_owned(),
            title: "taskrock 0.4.0".to_owned(),
            body: None,
            user_login: BOT_LOGIN.to_owned(),
            head_ref: "velnor/formula/taskrock".to_owned(),
            head_sha: old_sha,
            head_repo: "evil/homebrew-tap".to_owned(),
            base_ref: "main".to_owned(),
            merge_state_status: "BLOCKED".to_owned(),
            auto_merge: None,
        });
    }
    let out_fork = fork_pr.run();
    assert!(!out_fork.status.success());
    assert!(String::from_utf8_lossy(&out_fork.stderr).contains("unexpected open pull request"));

    let unmerged = ProposeHarness::new("unmerged-direct-merge");
    let text = taskrock_formula("0.4.1");
    let sha = unmerged.seed_remote_proposal_commit(
        "refs/heads/velnor/formula/taskrock",
        "Formula/taskrock.rb",
        &text,
        "0.4.1",
    );
    {
        let mut st = unmerged
            .server
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        st.unmerged_direct_merge = true;
        st.pulls.push(PullRecord {
            number: 55,
            id: "PR_55".to_owned(),
            title: "taskrock 0.4.1".to_owned(),
            body: Some(
                "Source release: https://github.com/tailrocks/taskrock/releases/tag/v0.4.1"
                    .to_owned(),
            ),
            user_login: BOT_LOGIN.to_owned(),
            head_ref: "velnor/formula/taskrock".to_owned(),
            head_sha: sha,
            head_repo: TAP_REPO.to_owned(),
            base_ref: "main".to_owned(),
            merge_state_status: "CLEAN".to_owned(),
            auto_merge: None,
        });
    }
    unmerged.write_candidate("taskrock", &text);
    let out_unmerged = unmerged.run();
    assert!(!out_unmerged.status.success());
    assert!(String::from_utf8_lossy(&out_unmerged.stderr).contains("did not merge pull request"));
}
