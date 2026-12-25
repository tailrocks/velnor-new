// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::symlink;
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

const NEITHER: &str = "neither the default branch";

fn verdict(
    lock: &str,
    exceptions: &str,
    served: &Served,
) -> Result<(bool, String), Box<dyn Error>> {
    fetch("pins-verdict", lock, exceptions, served)
}

#[test]
fn every_form_of_a_server_source_is_checked() -> TestResult {
    let sources = [
        "git+http://github.com/acme/shared",
        "git+https://github.com:443/acme/shared",
        "git+https://someone@GitHub.com./acme/shared.GIT",
        "git+ssh://git@github.com:22/acme/shared",
        "git+ssh://git@ssh.github.com:443/acme/shared.git",
        "git+git://github.com/acme/shared/",
    ];
    let mut wrong = Vec::new();
    for source in sources {
        for (commit, passes) in [(GOOD, true), (BAD, false)] {
            let served = off_main("diverged");
            let lock = package(&format!("{source}?rev={commit}#{commit}"));
            let (passed, stderr) = verdict(&lock, "", &served)?;
            if passed != passes
                || stderr.contains(NEITHER) == passes
                || served.count("/repos/acme/shared/compare/") != 1
            {
                wrong.push(format!("{source} {commit}: {stderr}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    let unused = locked(BAD).replace("[[package]]", "[[patch.unused]]");
    let (passed, stderr) = verdict(&unused, "", &off_main("diverged"))?;
    assert!(!passed && stderr.contains(NEITHER), "{stderr}");
    Ok(())
}

#[test]
fn the_server_of_the_run_decides_which_sources_are_checked() -> TestResult {
    let dot_com = package(&format!("git+https://github.com/acme/elsewhere#{OTHER}"));
    for (commit, passes) in [(GOOD, true), (BAD, false)] {
        let fixture = Fixture::new("pins-host", 0)?;
        fixture.repo.write_unstaged(
            "Cargo.lock",
            &(package(&format!("git+https://ghe.example/acme/shared#{commit}")) + &dot_com),
        );
        let served = off_main("diverged");
        let output = run(
            &fixture,
            &served,
            Some(TOKEN),
            &["--manifest-path", "Cargo.toml"],
            &[("VELNOR_SERVER_URL", "https://ghe.example:8443")],
        );
        assert_eq!(output.status.success(), passes, "{output:?}");
        assert_eq!(served.count("/repos/acme/shared/compare/"), 1);
        assert_eq!(served.count("/repos/acme/elsewhere"), 0);
    }
    Ok(())
}

#[test]
fn a_source_that_cannot_name_a_commit_of_a_repository_is_refused_unasked() -> TestResult {
    let sources = [
        format!("git+https://github.com/acme/shared/extra#{GOOD}"),
        format!("git+https://github.com/acme/..#{GOOD}"),
        format!("git+https://github.com/%61cme/shared#{GOOD}"),
        "git+https://github.com/acme/shared#HEAD".to_owned(),
        "git+https://github.com/acme/shared#../../tarball/HEAD?x=".to_owned(),
        "git+https://github.com/acme/shared?rev=main".to_owned(),
    ];
    let mut wrong = Vec::new();
    for source in sources {
        let served = github(&[(compare("HEAD"), status("identical"))]);
        let (passed, stderr) = verdict(&package(&source), "", &served)?;
        if passed || served.hits().len() != 1 {
            wrong.push(format!("{source}: {:?} {stderr}", served.hits()));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    Ok(())
}

#[test]
fn a_commit_without_history_in_common_passes_only_on_a_tag() -> TestResult {
    let commit = "abcdefabcdefabcdefabcdefabcdefabcdefabcd";
    let upper = commit.to_uppercase();
    for (tag, passes) in [(upper.as_str(), true), (OTHER, false)] {
        let served = github(&[
            (compare(commit), vec![Reply::status(404)]),
            (tags(1), tagged(&[tag])),
        ]);
        let (passed, stderr) = verdict(&locked(commit), "", &served)?;
        assert_eq!(passed, passes, "{stderr}");
        assert_eq!(stderr.contains(NEITHER), !passes, "{stderr}");
    }
    let (passed, stderr) = verdict(&locked(commit), "", &github(&[]))?;
    assert!(!passed && !stderr.contains(NEITHER), "{stderr}");
    Ok(())
}

#[test]
fn a_redirected_lookup_fails_and_is_not_followed() -> TestResult {
    let served = github(&[
        (compare(BAD), vec![Reply::redirect("/elsewhere")]),
        ("/elsewhere".to_owned(), status("ahead")),
    ]);
    let (passed, stderr) = verdict(&locked(BAD), "", &served)?;
    assert!(!passed, "{stderr}");
    assert_eq!(served.count("/elsewhere"), 0);
    Ok(())
}

#[test]
fn an_exception_needs_a_day_that_exists() -> TestResult {
    let cases = [
        ("2996-02-29", true),
        ("2999-12-31", true),
        ("2999-02-29", false),
        ("2999-04-31", false),
        ("2999-13-01", false),
        ("2999-01-00", false),
    ];
    let mut wrong = Vec::new();
    for (date, passes) in cases {
        let exceptions = exception("acme/shared", BAD, date);
        let (passed, stderr) = verdict(&locked(BAD), &exceptions, &off_main("diverged"))?;
        if passed != passes {
            wrong.push(format!("{date}: {stderr}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    Ok(())
}

#[test]
fn a_lock_or_exceptions_file_that_is_not_a_plain_file_of_the_checkout_is_refused() -> TestResult {
    const EXCEPTIONS: &str = ".velnor/pin-exceptions.toml";
    let marker = "do-not-print";
    let admitting = exception("acme/shared", BAD, "2999-01-01");
    let outside = Fixture::new("pins-outside", 0)?;
    outside.repo.write_unstaged("Cargo.lock", &locked(GOOD));
    let outside_manifest = outside.repo.root().join("Cargo.toml").display().to_string();
    let mut wrong = Vec::new();
    for case in [
        "linked file",
        "linked directory",
        "linked lock",
        "dangling lock",
        "oversized",
        "unparsable exceptions",
        "unparsable lock",
        "outside",
    ] {
        let fixture = Fixture::new("pins-files", 0)?;
        let root = fixture.repo.root();
        fixture.repo.write_unstaged("Cargo.lock", &locked(BAD));
        fixture
            .repo
            .write_unstaged("elsewhere/pin-exceptions.toml", &admitting);
        let mut manifest = "Cargo.toml".to_owned();
        let mut named = "Cargo";
        match case {
            "linked file" => {
                fs::create_dir(root.join(".velnor"))?;
                symlink(
                    root.join("elsewhere/pin-exceptions.toml"),
                    root.join(EXCEPTIONS),
                )?;
                named = EXCEPTIONS;
            }
            "linked directory" => {
                symlink(root.join("elsewhere"), root.join(".velnor"))?;
                named = EXCEPTIONS;
            }
            "linked lock" => {
                fs::remove_file(root.join("Cargo.lock"))?;
                fixture
                    .repo
                    .write_unstaged("elsewhere/Cargo.lock", &locked(GOOD));
                symlink(root.join("elsewhere/Cargo.lock"), root.join("Cargo.lock"))?;
            }
            "dangling lock" => {
                fs::remove_file(root.join("Cargo.lock"))?;
                symlink(root.join("elsewhere/absent"), root.join("Cargo.lock"))?;
            }
            "oversized" => {
                fixture
                    .repo
                    .write_unstaged(EXCEPTIONS, &(admitting.clone() + &"#\n".repeat(40_000)));
                named = EXCEPTIONS;
            }
            "unparsable exceptions" => {
                fixture
                    .repo
                    .write_unstaged(EXCEPTIONS, &format!("x = {marker}\n"));
                named = EXCEPTIONS;
            }
            "unparsable lock" => fixture
                .repo
                .write_unstaged("Cargo.lock", &format!("x = {marker}\n")),
            _ => {
                manifest.clone_from(&outside_manifest);
                named = "outside the checkout";
            }
        }
        let output = run(
            &fixture,
            &off_main("diverged"),
            Some(TOKEN),
            &["--manifest-path", &manifest],
            &[],
        );
        let stderr = String::from_utf8_lossy(&output.stderr);
        if output.status.success() || !stderr.contains(named) || stderr.contains(marker) {
            wrong.push(format!("{case}: {stderr}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    Ok(())
}
