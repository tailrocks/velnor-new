// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use velnor_gen::GenerateError;
use velnor_model::RepoPath;
use velnor_release::ReleaseError;

use crate::release_fixture::{APP, release_plz, release_view};
use crate::release_unguarded::expected_release;

type TestResult = Result<(), Box<dyn Error>>;

fn generated(from: &str, to: &str) -> Result<Result<(), GenerateError>, Box<dyn Error>> {
    let mut view = release_view(&[APP], Some("[[binaries]]\npackage = \"app\"\n"))?;
    view.files.insert(
        RepoPath::new("release-plz.toml")?,
        release_plz(&APP).replace(from, to).into_bytes(),
    );
    Ok(expected_release(&view).map(drop))
}

#[test]
fn release_plz_settings_that_let_cargo_build_repository_code_in_the_token_job_are_refused()
-> TestResult {
    for to in [
        "",
        "publish_no_verify = false",
        "publish = true\npublish_no_verify = false",
    ] {
        assert!(
            matches!(
                generated("git_only = true", to)?,
                Err(GenerateError::Release(
                    ReleaseError::PublishWithoutNoVerify { .. }
                ))
            ),
            "{to:?}"
        );
    }
    assert!(
        matches!(
            generated("semver_check = false", "semver_check = true")?,
            Err(GenerateError::Release(
                ReleaseError::SemverCheckNotFalse { .. }
            ))
        ),
        "semver_check"
    );
    Ok(())
}

#[test]
fn release_plz_settings_that_never_run_cargo_build_are_generated() -> TestResult {
    for to in [
        "git_only = true",
        "publish = false",
        "publish_no_verify = true\npublish_timeout = \"5m\"",
    ] {
        assert_eq!(generated("git_only = true", to)?, Ok(()), "{to:?}");
    }
    Ok(())
}
