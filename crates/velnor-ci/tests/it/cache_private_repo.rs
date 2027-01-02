// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::process::{Command, Output};

use crate::fetch::{Api, TestResult, serve_body};
use crate::io::Repo as Checkout;

const COMPILED: &str =
    "   Compiling app v0.1.0 (/work/lab/app)\n    Finished `dev` profile in 3.20s\n";
pub(crate) const TOKEN: &str = "ghs_job_token";
pub(crate) const PRIVATE: &str =
    r#"{"full_name":"acme/app","private":true,"visibility":"private"}"#;
const PUBLIC: &str = r#"{"full_name":"acme/app","private":false,"visibility":"public"}"#;
const INTERNAL: &str = r#"{"full_name":"acme/app","private":true,"visibility":"internal"}"#;
const OTHER: &str = r#"{"full_name":"acme/other","private":true,"visibility":"private"}"#;
pub(crate) const GIT_LOCK: &str = "version = 4\n[[package]]\nname = \"shared\"\nversion = \"1.0.0\"\nsource = \"git+https://github.com/acme/shared-lib?rev=abc#0123456789abcdef0123456789abcdef01234567\"\n";

struct Outcome {
    output: Output,
    written: String,
    api: Api,
}

impl Outcome {
    fn requests(&self) -> Vec<String> {
        self.api
            .requests
            .lock()
            .map_or_else(|_| Vec::new(), |requests| requests.clone())
    }
}

fn verdict(name: &str, status: u16, body: &str, token: Option<&str>) -> TestResult2 {
    let repo = Checkout::empty(name);
    let outputs = repo.root().join("github-output");
    let api = serve_body(status, body)?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_velnor-ci"));
    command
        .current_dir(repo.root())
        .args(["cache", "private-repo"])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("GITHUB_OUTPUT", &outputs)
        .env("GITHUB_REPOSITORY", "acme/app")
        .env("VELNOR_API_URL", &api.url);
    if let Some(token) = token {
        command.env("GITHUB_TOKEN", token);
    }
    let output = command.output()?;
    let written = fs::read_to_string(&outputs).unwrap_or_default();
    Ok(Outcome {
        output,
        written,
        api,
    })
}

type TestResult2 = Result<Outcome, Box<dyn std::error::Error>>;

#[test]
fn a_private_repository_is_reported_private_with_the_job_token() -> TestResult {
    let outcome = verdict("pr-private", 200, PRIVATE, Some(TOKEN))?;
    assert!(outcome.output.status.success(), "{:?}", outcome.output);
    assert_eq!(outcome.written, "private=true\n");
    assert_eq!(
        outcome.requests(),
        [format!(
            "get /repos/acme/app http/1.1 | authorization: bearer {TOKEN}"
        )]
    );
    Ok(())
}

const CONFIRMED_NOT_PRIVATE: &str = "private=false\n";
const UNAVAILABLE: &str = "private=false\nunavailable=true\n";

fn not_private(cases: &[(&str, u16, &str, Option<&str>)], expected: &str) -> TestResult {
    for (label, status, body, token) in cases {
        let outcome = verdict(&format!("pr-{label}"), *status, body, *token)?;
        assert!(
            outcome.output.status.success(),
            "{label}: {:?}",
            outcome.output
        );
        assert_eq!(outcome.written, expected, "{label}");
        if token.is_none() {
            assert!(outcome.requests().is_empty(), "{label}");
        }
    }
    Ok(())
}

#[test]
fn a_public_or_internal_repository_is_reported_not_private() -> TestResult {
    not_private(
        &[
            ("public", 200, PUBLIC, Some(TOKEN)),
            ("internal", 200, INTERNAL, Some(TOKEN)),
        ],
        CONFIRMED_NOT_PRIVATE,
    )
}

#[test]
fn a_failed_lookup_is_reported_not_private_and_still_exits_zero() -> TestResult {
    not_private(
        &[
            ("not-found", 404, r#"{"message":"Not Found"}"#, Some(TOKEN)),
            ("malformed", 200, "not json", Some(TOKEN)),
        ],
        UNAVAILABLE,
    )
}

#[test]
fn an_answer_that_does_not_prove_privacy_of_this_repository_is_reported_not_private() -> TestResult
{
    not_private(
        &[
            ("another-repository", 200, OTHER, Some(TOKEN)),
            (
                "no-private-field",
                200,
                r#"{"full_name":"acme/app"}"#,
                Some(TOKEN),
            ),
            (
                "no-visibility",
                200,
                r#"{"full_name":"acme/app","private":true}"#,
                Some(TOKEN),
            ),
            (
                "no-visibility-not-private",
                200,
                r#"{"full_name":"acme/app","private":false}"#,
                Some(TOKEN),
            ),
            (
                "enterprise-visibility",
                200,
                r#"{"full_name":"acme/app","private":true,"visibility":"enterprise"}"#,
                Some(TOKEN),
            ),
            (
                "unknown-visibility-not-private",
                200,
                r#"{"full_name":"acme/app","private":false,"visibility":"enterprise"}"#,
                Some(TOKEN),
            ),
            (
                "private-visibility-not-private",
                200,
                r#"{"full_name":"acme/app","private":false,"visibility":"private"}"#,
                Some(TOKEN),
            ),
            (
                "public-visibility-private",
                200,
                r#"{"full_name":"acme/app","private":true,"visibility":"public"}"#,
                Some(TOKEN),
            ),
            (
                "internal-visibility-not-private",
                200,
                r#"{"full_name":"acme/app","private":false,"visibility":"internal"}"#,
                Some(TOKEN),
            ),
            (
                "empty-visibility",
                200,
                r#"{"full_name":"acme/app","private":true,"visibility":""}"#,
                Some(TOKEN),
            ),
            (
                "no-full-name",
                200,
                r#"{"private":true,"visibility":"private"}"#,
                Some(TOKEN),
            ),
            ("no-token", 200, PRIVATE, None),
        ],
        UNAVAILABLE,
    )
}

#[test]
fn the_job_token_goes_only_to_an_https_api_or_a_loopback_host() -> TestResult {
    for api in [
        "http://127.0.0.1.evil.example",
        "http://127.0.0.1@evil.example",
        "http://localhost.evil.example",
        "http://evil.example",
        "ftp://127.0.0.1",
    ] {
        let repo = Checkout::empty("pr-untrusted-api");
        let outputs = repo.root().join("github-output");
        let output = Command::new(env!("CARGO_BIN_EXE_velnor-ci"))
            .current_dir(repo.root())
            .args(["cache", "private-repo"])
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("GITHUB_OUTPUT", &outputs)
            .env("GITHUB_REPOSITORY", "acme/app")
            .env("GITHUB_TOKEN", TOKEN)
            .env("VELNOR_API_URL", api)
            .output()?;
        assert!(output.status.success(), "{api}: {output:?}");
        assert_eq!(fs::read_to_string(&outputs)?, UNAVAILABLE, "{api}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("set VELNOR_API_URL"),
            "{api}: {output:?}"
        );
    }
    Ok(())
}

pub(crate) fn decide_with(repo: &Checkout, verdict: Option<&str>) -> (Output, String) {
    decide_in(repo, verdict, None)
}

pub(crate) fn decide_in(
    repo: &Checkout,
    verdict: Option<&str>,
    cargo_home: Option<&str>,
) -> (Output, String) {
    decide_env(repo, verdict, cargo_home, true)
}

pub(crate) fn decide_without_home(
    repo: &Checkout,
    verdict: Option<&str>,
    cargo_home: Option<&str>,
) -> (Output, String) {
    decide_env(repo, verdict, cargo_home, false)
}
fn decide_env(
    repo: &Checkout,
    verdict: Option<&str>,
    cargo_home: Option<&str>,
    home: bool,
) -> (Output, String) {
    let temp = repo.root().join("runner-temp");
    fs::create_dir_all(&temp).unwrap_or_else(|e| unreachable!("{e}"));
    fs::write(temp.join("velnor-run.log"), COMPILED).unwrap_or_else(|e| unreachable!("{e}"));
    let outputs = repo.root().join("github-output");
    let mut command = Command::new(env!("CARGO_BIN_EXE_velnor-ci"));
    command
        .args(["cache", "decide", "--target-dir", "target"])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("RUNNER_TEMP", &temp)
        .env("GITHUB_OUTPUT", &outputs)
        .env("GITHUB_REPOSITORY", "acme/app")
        .current_dir(repo.root());
    if home {
        command.env("HOME", repo.root().join("home"));
    }
    if let Some(verdict) = verdict {
        command.env("VELNOR_REPOSITORY_PRIVATE", verdict);
    }
    if let Some(cargo_home) = cargo_home {
        command.env("CARGO_HOME", repo.root().join(cargo_home));
    }
    velnor_test_support::isolate_mise(&mut command, repo.root());
    let output = command.output().unwrap_or_else(|e| unreachable!("{e}"));
    velnor_test_support::assert_no_temporary_mise_links();
    (output, fs::read_to_string(&outputs).unwrap_or_default())
}

pub(crate) fn private_checkout(name: &str, lock: &str) -> Checkout {
    let repo = Checkout::new(name);
    repo.write_unstaged("target/debug/incremental/app-1/work", "x");
    repo.write_unstaged("target/debug/deps/libapp.rlib", "rlib");
    repo.write_unstaged("Cargo.lock", lock);
    fs::create_dir_all(repo.root().join("home")).unwrap_or_else(|e| unreachable!("{e}"));
    repo
}

fn refused(repo: &Checkout, output: &Output, written: &str) {
    assert!(output.status.success(), "{output:?}");
    assert_eq!(written, "save=false\nsources=false\n", "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("not proven public"),
        "{output:?}"
    );
    assert!(repo.root().join("target/debug/incremental").is_dir());
}

#[test]
fn a_confirmed_private_repository_saves_the_base_caches_for_private_git_sources() {
    let repo = private_checkout("decide-private-repo", GIT_LOCK);
    let (output, written) = decide_with(&repo, Some("true"));
    assert!(output.status.success(), "{output:?}");
    assert_eq!(written, "save=true\nsources=true\n", "{output:?}");
    assert!(!repo.root().join("target/debug/incremental").exists());
}

#[test]
fn any_verdict_but_true_keeps_refusing_private_git_sources() {
    for (label, verdict) in [
        ("false", Some("false")),
        ("empty", Some("")),
        ("garbage", Some("yes")),
        ("unset", None),
    ] {
        let repo = private_checkout(&format!("decide-refused-{label}"), GIT_LOCK);
        let (output, written) = decide_with(&repo, verdict);
        refused(&repo, &output, &written);
    }
}

#[test]
fn the_decision_holds_no_token_and_asks_the_api_nothing() -> TestResult {
    let repo = private_checkout("decide-no-token", GIT_LOCK);
    let api = serve_body(200, PRIVATE)?;
    let temp = repo.root().join("runner-temp");
    fs::create_dir_all(&temp)?;
    fs::write(temp.join("velnor-run.log"), COMPILED)?;
    let output = Command::new(env!("CARGO_BIN_EXE_velnor-ci"))
        .args(["cache", "decide", "--target-dir", "target"])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("RUNNER_TEMP", &temp)
        .env("GITHUB_OUTPUT", repo.root().join("github-output"))
        .env("GITHUB_REPOSITORY", "acme/app")
        .env("GITHUB_TOKEN", TOKEN)
        .env("VELNOR_API_URL", &api.url)
        .env("HOME", repo.root().join("home"))
        .current_dir(repo.root())
        .output()?;
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        fs::read_to_string(repo.root().join("github-output"))?,
        "save=false\nsources=false\n"
    );
    assert!(api.requests.lock().map_err(|e| e.to_string())?.is_empty());
    Ok(())
}

fn refuses_lock(cases: &[(&str, &str)]) {
    for (label, lock) in cases {
        let repo = private_checkout(&format!("decide-private-other-{label}"), lock);
        let (output, written) = decide_with(&repo, Some("true"));
        refused(&repo, &output, &written);
    }
}

#[test]
fn a_private_repository_still_refuses_a_registry_or_a_patch() {
    refuses_lock(&[
        (
            "registry",
            "version = 4\n[[package]]\nname = \"dep\"\nversion = \"1.0.0\"\nsource = \"registry+https://private.example/index\"\n",
        ),
        (
            "patch",
            &format!(
                "{GIT_LOCK}[[patch.unused]]\nname = \"secret\"\nversion = \"1.0.0\"\nsource = \"git+https://example.com/private#123\"\n"
            ),
        ),
    ]);
}

#[test]
fn a_private_repository_still_refuses_a_git_url_with_credentials() {
    refuses_lock(&[
        (
            "credentials-in-url",
            "version = 4\n[[package]]\nname = \"dep\"\nversion = \"1.0.0\"\nsource = \"git+https://user:secret@github.com/acme/shared-lib#123\"\n",
        ),
        (
            "token-in-url",
            "version = 4\n[[package]]\nname = \"dep\"\nversion = \"1.0.0\"\nsource = \"git+https://ghp_abc@github.com/acme/shared-lib#123\"\n",
        ),
    ]);
}

#[test]
fn a_cargo_config_with_registries_or_sources_is_refused_even_in_a_private_repository() {
    for config in [
        "[registries.private]\nindex = \"sparse+https://registry.example.invalid/\"\n",
        "[source.mirror]\nregistry = \"https://registry.example.invalid/\"\n",
    ] {
        let repo = private_checkout("decide-private-config", GIT_LOCK);
        repo.write_unstaged(".cargo/config.toml", config);
        let (output, written) = decide_with(&repo, Some("true"));
        refused(&repo, &output, &written);
    }
}

#[test]
fn a_public_lock_needs_no_verdict() {
    let repo = private_checkout("decide-public-lock-no-verdict", "version = 4\n");
    let (output, written) = decide_with(&repo, None);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(written, "save=true\nsources=true\n");
}
