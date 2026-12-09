// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::process::{Command, Output};

use crate::fetch::{Api, TestResult, serve_body, serve_redirect};
use crate::io::Repo as Checkout;

const TOKEN: &str = "ghs_job_token_must_not_be_sent";
const PRIVATE: &str = r#"{"message":"Not Found"}"#;
const PUBLIC: &str = r#"{"full_name":"acme/app","private":false,"visibility":"public"}"#;
const NONSTANDARD_NOT_FOUND: &str = r#"{"message":"Repository not found"}"#;
const CLOSED_PROXY: &str = "http://127.0.0.1:9";
const PROXY_VARIABLES: [&str; 6] = [
    "ALL_PROXY",
    "all_proxy",
    "HTTPS_PROXY",
    "https_proxy",
    "HTTP_PROXY",
    "http_proxy",
];

fn run_recheck(
    name: &str,
    status: u16,
    body: &str,
) -> Result<(Output, String, Api), Box<dyn std::error::Error>> {
    let api = serve_body(status, body)?;
    run_recheck_api(name, api, &[], &[])
}

fn run_recheck_api(
    name: &str,
    api: Api,
    flags: &[&str],
    extra_env: &[(&str, &str)],
) -> Result<(Output, String, Api), Box<dyn std::error::Error>> {
    let repo = Checkout::empty(name);
    let outputs = repo.root().join("github-output");
    let output = Command::new(env!("CARGO_BIN_EXE_velnor-ci"))
        .current_dir(repo.root())
        .args(["cache", "private-recheck"])
        .args(flags)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("GITHUB_OUTPUT", &outputs)
        .env("GITHUB_REPOSITORY", "acme/app")
        .env("GITHUB_TOKEN", TOKEN)
        .env("VELNOR_API_URL", &api.url)
        .envs(extra_env.iter().copied())
        .output()?;
    let written = fs::read_to_string(outputs).unwrap_or_default();
    Ok((output, written, api))
}

fn assert_anonymous(api: &Api) -> TestResult {
    let requests = api.requests.lock().map_err(|error| error.to_string())?;
    assert_eq!(requests.as_slice(), ["get /repos/acme/app http/1.1 | "]);
    Ok(())
}

#[test]
fn an_anonymous_lookup_that_hides_the_repository_allows_the_private_cache_save() -> TestResult {
    let (output, written, api) = run_recheck("private-save-recheck", 404, PRIVATE)?;
    assert!(output.status.success(), "{output:?}");
    assert_eq!(written, "not_public=true\n");
    assert!(!String::from_utf8_lossy(&output.stderr).contains(TOKEN));
    assert_anonymous(&api)
}

#[test]
fn a_repository_that_is_public_at_save_time_refuses_the_private_cache_save() -> TestResult {
    let (output, written, api) = run_recheck("public-save-recheck", 200, PUBLIC)?;
    assert!(output.status.success(), "{output:?}");
    assert_eq!(written, "not_public=false\n");
    assert_anonymous(&api)
}

#[test]
fn a_private_lookup_response_does_not_prove_anonymous_invisibility() -> TestResult {
    let private = r#"{"full_name":"acme/app","private":true}"#;
    let (output, written, api) = run_recheck("private-response-save-recheck", 200, private)?;
    assert!(output.status.success(), "{output:?}");
    assert_eq!(written, "not_public=false\nunavailable=true\n");
    assert_anonymous(&api)
}

#[test]
fn an_unavailable_visibility_lookup_refuses_the_private_cache_save() -> TestResult {
    let (output, written, api) = run_recheck("failed-save-recheck", 500, "server error")?;
    assert!(output.status.success(), "{output:?}");
    assert_eq!(written, "not_public=false\nunavailable=true\n");
    assert_anonymous(&api)
}

#[test]
fn a_nonstandard_not_found_reply_refuses_the_private_cache_save() -> TestResult {
    let (output, written, api) =
        run_recheck("nonstandard-404-save-recheck", 404, NONSTANDARD_NOT_FOUND)?;
    assert!(output.status.success(), "{output:?}");
    assert_eq!(written, "not_public=false\nunavailable=true\n");
    assert_anonymous(&api)
}

#[test]
fn a_redirect_refuses_the_private_cache_save_without_following_it() -> TestResult {
    let api = serve_redirect("/repos/acme/app")?;
    let (output, written, api) = run_recheck_api("redirect-save-recheck", api, &[], &[])?;
    assert!(output.status.success(), "{output:?}");
    assert_eq!(written, "not_public=false\nunavailable=true\n");
    assert_anonymous(&api)
}

#[test]
fn a_proxy_variable_alone_cannot_change_the_visibility_verdict() -> TestResult {
    for variable in PROXY_VARIABLES {
        let api = serve_body(404, PRIVATE)?;
        let name = format!("proxy-variable-{variable}");
        let (output, written, api) = run_recheck_api(&name, api, &[], &[(variable, CLOSED_PROXY)])?;
        assert!(output.status.success(), "{variable}: {output:?}");
        assert_eq!(written, "not_public=true\n", "{variable}");
        assert_anonymous(&api)?;
    }
    Ok(())
}

#[test]
fn a_proxy_that_answers_not_found_does_not_turn_a_public_repository_into_not_public() -> TestResult
{
    let proxy = serve_body(404, PRIVATE)?;
    let api = serve_body(200, PUBLIC)?;
    let (output, written, api) = run_recheck_api(
        "proxy-answers-not-found",
        api,
        &[],
        &[("ALL_PROXY", proxy.url.as_str())],
    )?;
    assert!(output.status.success(), "{output:?}");
    assert_eq!(written, "not_public=false\n");
    assert_anonymous(&api)?;
    let proxied = proxy.requests.lock().map_err(|error| error.to_string())?;
    assert!(proxied.is_empty(), "{proxied:?}");
    Ok(())
}

#[test]
fn a_producer_recheck_fails_when_the_visibility_lookup_is_unavailable() -> TestResult {
    let api = serve_body(500, "server error")?;
    let (output, written, api) =
        run_recheck_api("failed-producer-recheck", api, &["--fail-unavailable"], &[])?;
    assert!(!output.status.success(), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("visibility lookup was unavailable"),
        "{output:?}"
    );
    assert!(!written.contains("not_public=true"), "{written}");
    assert_anonymous(&api)
}

#[test]
fn a_producer_recheck_still_allows_a_hidden_repository_to_save() -> TestResult {
    let api = serve_body(404, PRIVATE)?;
    let (output, written, api) = run_recheck_api(
        "private-producer-recheck",
        api,
        &["--fail-unavailable"],
        &[],
    )?;
    assert!(output.status.success(), "{output:?}");
    assert_eq!(written, "not_public=true\n");
    assert_anonymous(&api)
}
