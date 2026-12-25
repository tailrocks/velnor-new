// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::sync::Arc;

use super::*;
use crate::routes::{Reply, Served, serve as route};

const GOOD: &str = "1111111111111111111111111111111111111111";
const BAD: &str = "2222222222222222222222222222222222222222";
const OTHER: &str = "3333333333333333333333333333333333333333";

fn package(source: &str) -> String {
    format!("[[package]]\nname = \"p\"\nversion = \"0.1.0\"\nsource = \"{source}\"\n")
}

fn locked(commit: &str) -> String {
    package(&format!(
        "git+https://github.com/acme/shared?rev={commit}#{commit}"
    ))
}

fn compare(commit: &str) -> String {
    format!("/repos/acme/shared/compare/{commit}...HEAD?per_page=1")
}

fn tags(page: u32) -> String {
    format!("/repos/acme/shared/tags?per_page=100&page={page}")
}

fn status(status: &str) -> Vec<Reply> {
    vec![Reply::ok(format!("{{\"status\":\"{status}\"}}"))]
}

fn tagged(commits: &[&str]) -> Vec<Reply> {
    let entries: Vec<String> = commits
        .iter()
        .map(|commit| format!("{{\"commit\":{{\"sha\":\"{commit}\"}}}}"))
        .collect();
    vec![Reply::ok(format!("[{}]", entries.join(",")))]
}

fn github(routes: &[(String, Vec<Reply>)]) -> Served {
    let mut all: BTreeMap<String, Vec<Reply>> = routes.iter().cloned().collect();
    all.insert("/installation/token".to_owned(), vec![Reply::status(204)]);
    route(all)
}

fn off_main(state: &str) -> Served {
    github(&[
        (compare(GOOD), status("ahead")),
        (compare(BAD), status(state)),
        (tags(1), tagged(&[OTHER])),
    ])
}

fn exception(repository: &str, commit: &str, expires: &str) -> String {
    format!(
        "[[exception]]\nrepository = \"{repository}\"\ncommit = \"{commit}\"\nexpires = \"{expires}\"\nreason = \"moves with the next batch\"\n"
    )
}

fn run(
    fixture: &Fixture,
    served: &Served,
    token: Option<&str>,
    arguments: &[&str],
    extra: &[(&str, &str)],
) -> Output {
    let api = Api {
        url: served.api.clone(),
        requests: Arc::default(),
    };
    let mut environment = vec![("GITHUB_REPOSITORY_OWNER", "acme")];
    environment.extend_from_slice(extra);
    fixture.run_arguments(&api, token, None, arguments, &environment)
}

fn fetch(
    name: &str,
    lock: &str,
    exceptions: &str,
    served: &Served,
) -> Result<(bool, String), Box<dyn Error>> {
    let fixture = Fixture::new(name, 0)?;
    fixture.repo.write_unstaged("Cargo.lock", lock);
    if !exceptions.is_empty() {
        fixture
            .repo
            .write_unstaged(".velnor/pin-exceptions.toml", exceptions);
    }
    let output = run(
        &fixture,
        served,
        Some(TOKEN),
        &["--manifest-path", "Cargo.toml"],
        &[],
    );
    assert_eq!(served.count("/installation/token"), 1, "{output:?}");
    Ok((
        output.status.success(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    ))
}

#[test]
fn a_pin_of_the_default_branch_passes() -> TestResult {
    for state in ["ahead", "identical"] {
        let served = off_main(state);
        let (passed, stderr) = fetch("pins-main", &(locked(GOOD) + &locked(BAD)), "", &served)?;
        assert!(passed, "{state}: {stderr}");
        assert_eq!(served.count("/repos/acme/shared/compare/"), 2);
    }
    Ok(())
}

#[test]
fn a_pin_that_no_branch_or_tag_keeps_fails_and_is_named() -> TestResult {
    let sources = [
        (
            "diverged",
            format!("git+https://github.com/acme/shared?rev={BAD}#{BAD}"),
        ),
        (
            "behind",
            format!("git+https://github.com/acme/shared?rev={BAD}#{BAD}"),
        ),
        (
            "diverged",
            format!("git+ssh://git@github.com/acme/shared.git?rev={BAD}#{BAD}"),
        ),
        (
            "diverged",
            format!("git+https://github.com/Acme/shared?branch=x#{BAD}"),
        ),
    ];
    for (state, source) in sources {
        let served = github(&[
            (compare(GOOD), status("ahead")),
            (compare(BAD), status(state)),
            (compare(BAD).replace("/acme/", "/Acme/"), status(state)),
            (tags(1), tagged(&[OTHER])),
            (tags(1).replace("/acme/", "/Acme/"), tagged(&[])),
        ]);
        let (passed, stderr) = fetch("pins-off", &(locked(GOOD) + &package(&source)), "", &served)?;
        assert!(!passed, "{source}");
        assert!(
            stderr.to_lowercase().contains("acme/shared") && stderr.contains(BAD),
            "{stderr}"
        );
        assert!(!stderr.contains(GOOD), "{stderr}");
    }
    Ok(())
}

#[test]
fn a_tag_on_a_later_page_keeps_a_pin() -> TestResult {
    let served = github(&[
        (compare(BAD), status("diverged")),
        (tags(1), tagged(&[OTHER; 100])),
        (tags(2), tagged(&[BAD])),
    ]);
    let (passed, stderr) = fetch("pins-tag", &locked(BAD), "", &served)?;
    assert!(passed, "{stderr}");
    Ok(())
}

#[test]
fn a_dated_exception_admits_its_commit_only_until_it_ends_or_is_not_needed() -> TestResult {
    let far = "2999-01-01";
    let cases = [
        (
            "admitted",
            locked(BAD),
            exception("acme/shared", BAD, far),
            None,
        ),
        (
            "expired",
            locked(BAD),
            exception("acme/shared", BAD, "2000-01-01"),
            Some("expired"),
        ),
        (
            "other commit",
            locked(BAD),
            exception("acme/shared", OTHER, far),
            Some(BAD),
        ),
        (
            "pin moved",
            locked(GOOD),
            exception("acme/shared", BAD, far),
            Some("remove it"),
        ),
        (
            "on main now",
            locked(GOOD),
            exception("acme/shared", GOOD, far),
            Some("remove it"),
        ),
        (
            "no reason",
            locked(BAD),
            exception("acme/shared", BAD, far).replace("moves with the next batch", " "),
            Some("needs a reason"),
        ),
        (
            "bad date",
            locked(BAD),
            exception("acme/shared", BAD, "soon"),
            Some("YYYY-MM-DD"),
        ),
    ];
    for (case, lock, exceptions, failure) in cases {
        let (passed, stderr) = fetch("pins-exception", &lock, &exceptions, &off_main("diverged"))?;
        match failure {
            None => assert!(passed, "{case}: {stderr}"),
            Some(text) => assert!(!passed && stderr.contains(text), "{case}: {stderr}"),
        }
    }
    Ok(())
}

#[test]
fn an_api_failure_fails_the_fetch_without_calling_the_pin_off_main() -> TestResult {
    let compare_fails = github(&[(compare(BAD), vec![Reply::status(500)])]);
    let tags_fail = github(&[
        (compare(BAD), status("diverged")),
        (tags(1), vec![Reply::status(500)]),
    ]);
    for served in [compare_fails, tags_fail] {
        let (passed, stderr) = fetch("pins-api", &locked(BAD), "", &served)?;
        assert!(!passed);
        assert!(!stderr.contains("neither the default branch"), "{stderr}");
    }
    Ok(())
}

#[test]
fn other_owners_and_registries_need_no_request() -> TestResult {
    let served = github(&[]);
    let lock = package(&format!(
        "git+https://github.com/elsewhere/lib?rev={BAD}#{BAD}"
    )) + &package("registry+https://github.com/rust-lang/crates.io-index");
    let (passed, stderr) = fetch("pins-foreign", &lock, "", &served)?;
    assert!(passed, "{stderr}");
    assert_eq!(served.hits().len(), 1);
    Ok(())
}

#[test]
fn without_a_token_nothing_is_checked() -> TestResult {
    let fixture = Fixture::new("pins-offline", 0)?;
    fixture.repo.write_unstaged("Cargo.lock", &locked(BAD));
    let served = github(&[]);
    let output = run(
        &fixture,
        &served,
        None,
        &["--manifest-path", "Cargo.toml"],
        &[],
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(served.hits(), []);
    Ok(())
}

#[test]
fn a_pin_cannot_be_checked_without_the_owner() -> TestResult {
    let fixture = Fixture::new("pins-owner", 0)?;
    fixture.repo.write_unstaged("Cargo.lock", &locked(BAD));
    let served = github(&[]);
    let output = run(
        &fixture,
        &served,
        Some(TOKEN),
        &["--manifest-path", "Cargo.toml"],
        &[("GITHUB_REPOSITORY_OWNER", "")],
    );
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("GITHUB_REPOSITORY_OWNER"));
    Ok(())
}

fn encoded(path: &str) -> String {
    path.bytes()
        .flat_map(|byte| [byte >> 4, byte & 15])
        .filter_map(|nibble| char::from_digit(u32::from(nibble), 16))
        .collect()
}

#[test]
fn every_listed_lock_is_checked_and_keeps_its_exception() -> TestResult {
    let listed = format!(
        "[[\"{}\",true],[\"{}\",false]]",
        encoded("Cargo.toml"),
        encoded("tool/Cargo.toml")
    );
    for (exceptions, passes) in [
        (String::new(), false),
        (exception("acme/shared", BAD, "2999-01-01"), true),
    ] {
        let fixture = Fixture::new("pins-listed", 0)?;
        fixture.repo.write_unstaged("Cargo.lock", &locked(GOOD));
        fixture.repo.write_unstaged("tool/Cargo.toml", "");
        fixture.repo.write_unstaged("tool/Cargo.lock", &locked(BAD));
        fixture
            .repo
            .write_unstaged(".velnor/pin-exceptions.toml", &exceptions);
        let served = off_main("diverged");
        let output = run(
            &fixture,
            &served,
            Some(TOKEN),
            &["--manifests-env", "LISTED"],
            &[("LISTED", &listed)],
        );
        assert_eq!(output.status.success(), passes, "{output:?}");
    }
    Ok(())
}
