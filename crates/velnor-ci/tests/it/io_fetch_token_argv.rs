// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;

use crate::fetch::{Fixture, TOKEN, TestResult, credential, script, serve};

const URLS: [&str; 5] = [
    "https://127.0.0.1:1/acme/private.git",
    "http://127.0.0.1:1/acme/private.git",
    "ssh://git@127.0.0.1/acme/private.git",
    "ssh://127.0.0.1/acme/private.git",
    "git@127.0.0.1:acme/private.git",
];

#[test]
fn a_git_trace_of_the_authenticated_fetch_shows_no_token_in_any_process_argument() -> TestResult {
    let fixture = Fixture::new("fetch-trace", 0)?;
    let root = fixture.repo.root().to_path_buf();
    fs::write(root.join("urls"), URLS.join(" "))?;
    script(
        &root.join("trusted/bin/cargo"),
        &format!(
            "echo \"$*\" > {log}/cargo.args\nfor url in $(cat {root}/urls); do GIT_TRACE=1 /usr/bin/git ls-remote \"$url\" >/dev/null 2>>{log}/git.trace; done\nexit 0",
            log = root.join("log").display(),
            root = root.display()
        ),
    )?;
    let api = serve(204)?;
    let output = fixture.run_with(
        &api,
        Some(TOKEN),
        None,
        &["Cargo.toml"],
        &[("VELNOR_SERVER_URL", "https://127.0.0.1:1")],
    );
    assert!(output.status.success(), "{output:?}");
    let trace = fixture.log("git.trace");
    let spawned = trace
        .lines()
        .filter(|line| line.contains("run_command") && line.contains("remote-https"))
        .count();
    assert_eq!(spawned, URLS.len(), "{trace}");
    for secret in [TOKEN, credential().as_str(), "x-access-token"] {
        assert!(!trace.contains(secret), "{secret}\n{trace}");
        assert!(!fixture.log("cargo.args").contains(secret), "{secret}");
    }
    Ok(())
}
