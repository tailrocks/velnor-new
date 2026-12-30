// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::*;

const LOOKUP: &str = "/installation/repositories?per_page=1";
const METADATA: &str = r#"{"roots":{"Cargo.toml":{"members":[]},"tool/Cargo.toml":{"members":[]}},"manifests":{},"layout":""}"#;

fn of_vendor(commit: &str) -> String {
    package(&format!(
        "git+https://github.com/vendor/shared?rev={commit}#{commit}"
    ))
}

fn registry() -> String {
    package("registry+https://github.com/rust-lang/crates.io-index")
}

fn private_owner(lookup: Reply) -> Served {
    let theirs = |commit| compare(commit).replace("/acme/", "/vendor/");
    github(&[
        (LOOKUP.to_owned(), vec![lookup]),
        (compare(GOOD), status("ahead")),
        (theirs(GOOD), status("ahead")),
        (theirs(BAD), status("diverged")),
        (compare(BAD), status("diverged")),
        (tags(1).replace("/acme/", "/vendor/"), tagged(&[OTHER])),
    ])
}

fn installed() -> Reply {
    Reply::ok(r#"{"total_count":1,"repositories":[{"full_name":"vendor/shared"}]}"#)
}

#[test]
fn a_pin_of_the_owner_of_the_private_sources_is_checked() -> TestResult {
    let served = private_owner(installed());
    let (passed, stderr) = fetch("pins-vendor", &of_vendor(BAD), "", &served)?;
    assert!(
        !passed && stderr.contains("vendor/shared") && stderr.contains(NEITHER),
        "{stderr}"
    );

    let served = private_owner(installed());
    let lock = of_vendor(GOOD)
        + &package(&format!(
            "git+https://github.com/elsewhere/lib?rev={BAD}#{BAD}"
        ));
    let (passed, stderr) = fetch("pins-vendor", &lock, "", &served)?;
    assert!(passed, "{stderr}");
    assert_eq!(served.count("/repos/vendor/shared/compare/"), 1);
    assert_eq!(served.count("/repos/elsewhere/"), 0);

    let admitted = exception("vendor/shared", BAD, "2999-01-01");
    let served = private_owner(installed());
    let (passed, stderr) = fetch("pins-vendor", &of_vendor(BAD), &admitted, &served)?;
    assert!(passed, "{stderr}");
    Ok(())
}

#[test]
fn an_unknown_owner_of_the_private_sources_fails_the_fetch() -> TestResult {
    for lookup in [
        Reply::status(500),
        Reply::ok(r#"{"repositories":[]}"#),
        Reply::ok(r#"{"repositories":[{"full_name":"/shared"}]}"#),
        Reply::ok(r#"{"repositories":[{"full_name":"bad--owner/shared"}]}"#),
    ] {
        let served = private_owner(lookup);
        let (passed, stderr) = fetch("pins-unknown", &of_vendor(BAD), "", &served)?;
        assert!(!passed, "{stderr}");
        assert!(!stderr.contains(NEITHER), "{stderr}");
    }
    Ok(())
}

#[test]
fn a_fetch_of_one_root_keeps_the_exceptions_of_the_others() -> TestResult {
    let far = "2999-01-01";
    let cases = [
        (
            "needed elsewhere",
            locked(GOOD),
            locked(BAD),
            exception("acme/shared", BAD, far),
            true,
        ),
        (
            "needed nowhere",
            locked(GOOD),
            locked(BAD),
            exception("acme/shared", OTHER, far),
            false,
        ),
        (
            "private owner elsewhere",
            registry(),
            of_vendor(BAD),
            exception("vendor/shared", BAD, far),
            true,
        ),
        (
            "listed and kept",
            locked(GOOD),
            locked(BAD),
            exception("acme/shared", GOOD, far),
            false,
        ),
    ];
    for (case, listed, other, exceptions, passes) in cases {
        let fixture = Fixture::new("pins-roots", 0)?;
        fixture.repo.write_unstaged("Cargo.lock", &listed);
        fixture.repo.write_unstaged("tool/Cargo.toml", "");
        fixture.repo.write_unstaged("tool/Cargo.lock", &other);
        fixture
            .repo
            .write_unstaged(".velnor/rust-metadata.json", METADATA);
        fixture
            .repo
            .write_unstaged(".velnor/pin-exceptions.toml", &exceptions);
        let output = run(
            &fixture,
            &private_owner(installed()),
            Some(TOKEN),
            &["--manifest-path", "Cargo.toml"],
            &[],
        );
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.success(), passes, "{case}: {stderr}");
        assert_eq!(stderr.contains("remove it"), !passes, "{case}: {stderr}");
    }
    Ok(())
}
