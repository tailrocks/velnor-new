// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::sync::PoisonError;

use super::harness::{ProposeHarness, TOKEN, extraheader_encoded, taskrock_formula};

#[test]
fn github_actions_emits_and_flushes_masks_before_running_git() {
    let harness = ProposeHarness::new("flush-masks");
    harness.write_candidate("taskrock", &taskrock_formula("0.4.1"));

    let (status, _all, before_git) = harness.run_capturing_merged();
    assert!(status.success());

    let encoded = extraheader_encoded();
    assert!(
        before_git.contains(&format!("::add-mask::{encoded}\n")),
        "before git: {before_git}"
    );
    assert!(
        before_git.contains(&format!("::add-mask::{TOKEN}\n")),
        "before git: {before_git}"
    );
}

#[test]
fn git_stderr_and_github_http_errors_redact_raw_and_encoded_tokens() {
    let encoded = extraheader_encoded();

    let mut git_leak = ProposeHarness::new("git-stderr-redact");
    git_leak.write_candidate("taskrock", &taskrock_formula("0.4.1"));
    git_leak.env_overrides = vec![("GIT_PUSH_LEAK".to_owned(), TOKEN.to_owned())];
    let git_out = git_leak.run();
    assert!(!git_out.status.success());
    let git_err = String::from_utf8_lossy(&git_out.stderr);
    assert!(!git_err.contains(TOKEN), "token leaked: {git_err}");
    assert!(!git_err.contains(&encoded), "encoded leaked: {git_err}");
    assert!(git_err.contains("***"), "missing mask marker: {git_err}");

    let http_leak = ProposeHarness::new("http-err-redact");
    http_leak.write_candidate("taskrock", &taskrock_formula("0.4.1"));
    {
        let mut st = http_leak
            .server
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        st.fail_post_pull_body = Some(format!(
            "upstream failure token={TOKEN} basic={encoded} extra=AUTHORIZATION: basic {encoded}"
        ));
    }
    let http_out = http_leak.run();
    assert!(!http_out.status.success());
    let http_err = String::from_utf8_lossy(&http_out.stderr);
    assert!(!http_err.contains(TOKEN), "token leaked: {http_err}");
    assert!(!http_err.contains(&encoded), "encoded leaked: {http_err}");
}
