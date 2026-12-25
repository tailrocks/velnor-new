// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::os::unix::fs::symlink;

use super::*;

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
