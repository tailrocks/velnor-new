// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::process::Command;
use std::sync::PoisonError;

use super::harness::{BOT_EMAIL, BOT_LOGIN, ProposeHarness, TAP_REPO, TOKEN, taskrock_formula};
use super::server::PullRecord;

#[test]
fn valid_candidate_pushes_with_lease_opens_pr_enables_auto_merge_and_reruns_unchanged() {
    let mut harness = ProposeHarness::new("happy-path");
    harness.server_url = "HTTPS://github.example.test".to_owned();
    let formula_text = taskrock_formula("0.4.1");
    harness.write_candidate("taskrock", &formula_text);

    let out = harness.run();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let ref_sha = harness
        .bare_ref("refs/heads/velnor/formula/taskrock")
        .unwrap_or_else(|| unreachable!("remote ref must exist"));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(
        stdout.trim(),
        format!(
            "taskrock: proposed 0.4.1 in https://github.example.test/{TAP_REPO}/pull/10 at {ref_sha}"
        )
    );

    let show = Command::new("git")
        .arg(format!("--git-dir={}", harness.bare_repo.display()))
        .args(["show", "-s", "--format=%an|%ae|%cn|%ce|%B", &ref_sha])
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(show.status.success());
    let commit_info = String::from_utf8_lossy(&show.stdout);
    assert!(commit_info.starts_with(&format!(
        "{BOT_LOGIN}|{BOT_EMAIL}|{BOT_LOGIN}|{BOT_EMAIL}|taskrock 0.4.1"
    )));
    assert!(commit_info.contains(&format!("Signed-off-by: {BOT_LOGIN} <{BOT_EMAIL}>")));

    let shim_log = fs::read_to_string(&harness.shim_log).unwrap_or_default();
    assert!(shim_log.contains("arg:--force-with-lease=refs/heads/velnor/formula/taskrock:"));
    assert!(!shim_log.contains("arg:--force\n"));
    assert!(shim_log.contains("arg:--no-follow-tags"));
    assert!(shim_log.contains("arg:--recurse-submodules=no"));
    assert!(shim_log.contains("git_terminal_prompt:0"));
    assert!(shim_log.contains("github_token:unset"));
    assert!(shim_log.contains("gh_token:unset"));
    assert!(shim_log.contains("git_config_count:2"));
    assert!(shim_log.contains(
        "git_config_key_0:http.https://github.example.test/tailrocks/homebrew-tap.git.extraheader"
    ));
    assert!(shim_log.contains("git_config_value_0:\n"));
    assert!(shim_log.contains(
        "git_config_key_1:http.https://github.example.test/tailrocks/homebrew-tap.git.extraheader"
    ));

    let reqs = harness.server.requests();
    let expected_auth = format!("Bearer {TOKEN}");
    assert!(
        reqs.iter()
            .all(|r| r.authorization.as_deref() == Some(expected_auth.as_str()))
    );
    assert!(reqs.iter().any(|r| r.method == "POST"
        && r.path == format!("/repos/{TAP_REPO}/pulls")
        && r.body.contains("\"title\":\"taskrock 0.4.1\"")
        && r.body.contains("\"head\":\"velnor/formula/taskrock\"")
        && r.body.contains("\"base\":\"main\"")));
    assert!(reqs.iter().any(|r| r.method == "POST"
        && r.path == "/graphql"
        && r.body.contains("enablePullRequestAutoMerge")));

    harness
        .server
        .state
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .requests
        .clear();
    let _ = fs::remove_file(&harness.shim_log);

    let second = harness.run();
    assert!(second.status.success());
    assert_eq!(
        String::from_utf8_lossy(&second.stdout).trim(),
        "taskrock: unchanged"
    );
    let second_shim = fs::read_to_string(&harness.shim_log).unwrap_or_default();
    assert!(!second_shim.contains("arg:push\n"));
    let second_reqs = harness.server.requests();
    assert!(
        !second_reqs
            .iter()
            .any(|r| r.method == "POST" && r.path.contains("/pulls"))
    );
    assert!(!second_reqs.iter().any(|r| r.method == "PATCH"));
}

#[test]
fn existing_pr_with_stale_metadata_and_mismatched_auto_merge_is_reconciled() {
    let harness = ProposeHarness::new("reconcile-existing");
    let old_text = taskrock_formula("0.4.0");
    let old_sha = harness.seed_remote_proposal_commit(
        "refs/heads/velnor/formula/taskrock",
        "Formula/taskrock.rb",
        &old_text,
        "0.4.0",
    );
    {
        let mut st = harness
            .server
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        st.pulls.push(PullRecord {
            number: 77,
            id: "PR_77".to_owned(),
            title: "stale title".to_owned(),
            body: Some("stale body".to_owned()),
            user_login: BOT_LOGIN.to_owned(),
            head_ref: "velnor/formula/taskrock".to_owned(),
            head_sha: old_sha,
            head_repo: TAP_REPO.to_owned(),
            base_ref: "main".to_owned(),
            merge_state_status: "BLOCKED".to_owned(),
            auto_merge: Some((
                "SQUASH".to_owned(),
                Some("wrong headline".to_owned()),
                Some("wrong body".to_owned()),
            )),
        });
    }
    harness.write_candidate("taskrock", &taskrock_formula("0.4.1"));

    let out = harness.run();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let reqs = harness.server.requests();
    let expected_auth = format!("Bearer {TOKEN}");
    assert!(
        reqs.iter()
            .all(|r| r.authorization.as_deref() == Some(expected_auth.as_str()))
    );
    assert!(reqs.iter().any(|r| r.method == "POST"
        && r.path == "/graphql"
        && r.body.contains("disablePullRequestAutoMerge")));
    assert!(reqs.iter().any(|r| r.method == "PATCH"
        && r.path == format!("/repos/{TAP_REPO}/pulls/77")
        && r.body.contains("\"title\":\"taskrock 0.4.1\"")));
    assert!(reqs.iter().any(|r| r.method == "POST"
        && r.path == "/graphql"
        && r.body.contains("enablePullRequestAutoMerge")));
}

#[test]
fn clean_pr_merges_directly_via_graphql() {
    let harness = ProposeHarness::new("direct-merge");
    let text = taskrock_formula("0.4.1");
    let sha = harness.seed_remote_proposal_commit(
        "refs/heads/velnor/formula/taskrock",
        "Formula/taskrock.rb",
        &text,
        "0.4.1",
    );
    {
        let mut st = harness
            .server
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        st.pulls.push(PullRecord {
            number: 88,
            id: "PR_88".to_owned(),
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
    harness.write_candidate("taskrock", &text);

    let out = harness.run();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let st = harness
        .server
        .state
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    assert_eq!(st.merged_pull_numbers, vec![88]);
    assert!(
        !st.requests
            .iter()
            .any(|r| r.body.contains("enablePullRequestAutoMerge"))
    );
}

#[test]
fn enable_auto_merge_error_falls_back_to_direct_merge_when_clean() {
    let harness = ProposeHarness::new("enable-fallback-merge");
    harness
        .server
        .state
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .flip_clean_on_enable_error = true;
    harness.write_candidate("taskrock", &taskrock_formula("0.4.1"));

    let out = harness.run();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let st = harness
        .server
        .state
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    assert_eq!(st.merged_pull_numbers, vec![10]);
}

#[test]
fn graphql_head_oid_lag_and_unknown_merge_state_settle_before_enabling() {
    let harness = ProposeHarness::new("graphql-lag");
    {
        let mut st = harness
            .server
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        st.lag_stale_oid = Some(("0".repeat(40), 1));
        st.lag_unknown_polls = 2;
    }
    harness.write_candidate("taskrock", &taskrock_formula("0.4.1"));

    let out = harness.run();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let polls = harness
        .server
        .requests()
        .iter()
        .filter(|r| r.path == "/graphql" && r.body.contains("pullRequest(number:"))
        .count();
    assert_eq!(polls, 3);
}

#[test]
fn moved_remote_ref_is_left_untouched_and_stale_branch_recovers() {
    let mut harness = ProposeHarness::new("moved-ref");
    let newer_text = taskrock_formula("0.4.2");
    let racer_sha = harness.seed_remote_proposal_commit(
        "refs/heads/velnor/formula/taskrock",
        "Formula/taskrock.rb",
        &taskrock_formula("0.4.0"),
        "0.4.0",
    );
    let _ = Command::new("git")
        .arg(format!("--git-dir={}", harness.bare_repo.display()))
        .args(["update-ref", "-d", "refs/heads/velnor/formula/taskrock"])
        .output();
    harness.write_candidate("taskrock", &newer_text);
    harness.env_overrides = vec![("GIT_SIMULATE_RACE_SHA".to_owned(), racer_sha.clone())];

    let failed = harness.run();
    assert!(!failed.status.success());
    let err = String::from_utf8_lossy(&failed.stderr);
    assert!(err.contains("moved while it was proposed"), "stderr: {err}");
    assert_eq!(
        harness
            .bare_ref("refs/heads/velnor/formula/taskrock")
            .as_deref(),
        Some(racer_sha.as_str())
    );

    harness.env_overrides.clear();
    let recovered = harness.run();
    assert!(
        recovered.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&recovered.stderr)
    );
    let final_sha = harness
        .bare_ref("refs/heads/velnor/formula/taskrock")
        .unwrap_or_else(|| unreachable!("remote ref missing"));
    assert_ne!(final_sha, racer_sha);
}

#[test]
fn shallow_checkout_unshallows_and_succeeds() {
    let harness = ProposeHarness::new("shallow-checkout");
    harness.checkout.write("bump.txt", "1\n");
    harness.checkout.commit();
    harness.checkout.git(&["push", "--quiet", "origin", "main"]);

    let shallow_dir = harness.checkout.root().join(".tmp-shallow");
    let remote_file_url = format!("file://{}", harness.bare_repo.display());
    let cloned = Command::new("git")
        .args([
            "clone",
            "--depth=1",
            "--quiet",
            &remote_file_url,
            &shallow_dir.to_string_lossy(),
        ])
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(cloned.status.success());

    let shallow_cand = shallow_dir.join("candidate/Formula");
    fs::create_dir_all(&shallow_cand).unwrap_or_else(|e| unreachable!("{e}"));
    fs::write(shallow_cand.join("taskrock.rb"), taskrock_formula("0.4.1"))
        .unwrap_or_else(|e| unreachable!("{e}"));

    let out = harness.run_in(
        &shallow_dir,
        &["homebrew", "propose", "--candidate-dir", "candidate"],
    );
    let _ = fs::remove_dir_all(&shallow_dir);
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let shim_log = fs::read_to_string(&harness.shim_log).unwrap_or_default();
    assert!(shim_log.contains("arg:--unshallow"));
}
