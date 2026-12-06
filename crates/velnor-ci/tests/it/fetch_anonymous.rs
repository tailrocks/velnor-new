// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::process::Output;

use crate::fetch::{Fixture, TOKEN, TestResult, script, serve};

const CLOSED: &str = "http://127.0.0.1:9";

fn offline_cargo(fixture: &Fixture) -> TestResult {
    let log = fixture.repo.root().join("log");
    script(
        &fixture.repo.root().join("trusted/bin/cargo"),
        &format!(
            "env > {log}/cargo.env\necho \"$*\" > {log}/cargo.args\n[ -d \"$CARGO_HOME/git/db/dep-1\" ] || {{ echo 'network unreachable' >&2; exit 101; }}",
            log = log.display()
        ),
    )
}

fn run(
    fixture: &Fixture,
    token: Option<&str>,
) -> Result<(Output, crate::fetch::Api), Box<dyn std::error::Error>> {
    let api = serve(204)?;
    let output = fixture.run_arguments(
        &api,
        token,
        None,
        &["--anonymous", "--manifest-path", "Cargo.toml"],
        &[
            ("HTTPS_PROXY", CLOSED),
            ("HTTP_PROXY", CLOSED),
            ("ALL_PROXY", CLOSED),
        ],
    );
    Ok((output, api))
}

#[test]
fn fetch_anonymous_a_git_dependency_in_git_db_fetches_with_the_network_unreachable() -> TestResult {
    let fixture = Fixture::new("fetch-anonymous-present", 0)?;
    offline_cargo(&fixture)?;
    fs::create_dir_all(fixture.repo.root().join("home/.cargo/git/db/dep-1"))?;
    let (output, api) = run(&fixture, None)?;
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        fixture.log("cargo.args").trim(),
        "fetch --locked --manifest-path Cargo.toml --config net.offline=false"
    );
    let environment = fixture.log("cargo.env");
    for wanted in [
        "GIT_ALLOW_PROTOCOL=https",
        "core.hooksPath",
        "HTTPS_PROXY=http://127.0.0.1:9",
    ] {
        assert!(environment.contains(wanted), "{wanted}\n{environment}");
    }
    for forbidden in ["extraheader", "insteadOf", "AUTHORIZATION", "RUSTC="] {
        assert!(
            !environment.contains(forbidden),
            "{forbidden}\n{environment}"
        );
    }
    assert!(
        api.requests.lock().map_err(|e| e.to_string())?.is_empty(),
        "nothing is revoked"
    );
    Ok(())
}

#[test]
fn fetch_anonymous_a_git_dependency_missing_from_git_db_fails_closed() -> TestResult {
    let fixture = Fixture::new("fetch-anonymous-missing", 0)?;
    offline_cargo(&fixture)?;
    let (output, api) = run(&fixture, None)?;
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("cargo fetch for") && !stderr.contains("fork"),
        "{stderr}"
    );
    assert!(api.requests.lock().map_err(|e| e.to_string())?.is_empty());
    Ok(())
}

#[test]
fn fetch_anonymous_refuses_a_set_private_token_before_running_anything() -> TestResult {
    let fixture = Fixture::new("fetch-anonymous-token", 0)?;
    offline_cargo(&fixture)?;
    let (output, api) = run(&fixture, Some(TOKEN))?;
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("VELNOR_PRIVATE_TOKEN"));
    assert_eq!(fixture.log("cargo.args"), "");
    assert!(
        api.requests.lock().map_err(|e| e.to_string())?.is_empty(),
        "nothing is revoked"
    );
    Ok(())
}
