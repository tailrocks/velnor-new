// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::process::{Command, Output};

use crate::fetch::{Api, TestResult, serve_body};
use crate::io::Repo as Checkout;

const TOKEN: &str = "ghs_job_token_must_not_be_sent";
const PRIVATE: &str = r#"{"message":"Not Found"}"#;
const PUBLIC: &str = r#"{"full_name":"acme/app","private":false,"visibility":"public"}"#;

fn run_recheck(
    name: &str,
    status: u16,
    body: &str,
) -> Result<(Output, String, Api), Box<dyn std::error::Error>> {
    let repo = Checkout::empty(name);
    let outputs = repo.root().join("github-output");
    let api = serve_body(status, body)?;
    let output = Command::new(env!("CARGO_BIN_EXE_velnor-ci"))
        .current_dir(repo.root())
        .args(["cache", "private-recheck"])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("GITHUB_OUTPUT", &outputs)
        .env("GITHUB_REPOSITORY", "acme/app")
        .env("GITHUB_TOKEN", TOKEN)
        .env("VELNOR_API_URL", &api.url)
        .output()?;
    let written = fs::read_to_string(outputs)?;
    Ok((output, written, api))
}

fn assert_anonymous(api: &Api) -> TestResult {
    let requests = api.requests.lock().map_err(|error| error.to_string())?;
    assert_eq!(requests, ["get /repos/acme/app http/1.1 | "]);
    Ok(())
}

#[test]
fn an_anonymous_lookup_that_hides_the_repository_allows_the_private_cache_save() -> TestResult {
    let (output, written, api) = run_recheck("private-save-recheck", 404, PRIVATE)?;
    assert!(output.status.success(), "{output:?}");
    assert_eq!(written, "private=true\n");
    assert!(!String::from_utf8_lossy(&output.stderr).contains(TOKEN));
    assert_anonymous(&api)
}

#[test]
fn a_repository_that_is_public_at_save_time_refuses_the_private_cache_save() -> TestResult {
    let (output, written, api) = run_recheck("public-save-recheck", 200, PUBLIC)?;
    assert!(output.status.success(), "{output:?}");
    assert_eq!(written, "private=false\n");
    assert_anonymous(&api)
}

#[test]
fn an_unavailable_visibility_lookup_refuses_the_private_cache_save() -> TestResult {
    let (output, written, api) = run_recheck("failed-save-recheck", 500, "server error")?;
    assert!(output.status.success(), "{output:?}");
    assert_eq!(written, "private=false\nunavailable=true\n");
    assert_anonymous(&api)
}
