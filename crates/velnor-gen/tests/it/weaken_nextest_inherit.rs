// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::facts::TestResult;
use crate::pipeline::{pin_helper, view, workflow};
use crate::weaken_scope::named;

const NEXTEST: &str = ".config/nextest.toml";

#[test]
fn weakening_child_override_shadows_parent_retry_setting() -> TestResult {
    let config = "[profile.base]\ninherits = \"default\"\n\n[[profile.base.overrides]]\nfilter = \"all()\"\nretries = 3\n\n[profile.ci]\ninherits = \"base\"\n\n[[profile.ci.overrides]]\nfilter = \"all()\"\nretries = 1\n";
    let findings = named(&[(NEXTEST, config)], false)?;
    assert!(!findings.iter().any(|finding| {
        finding.starts_with(
            ".config/nextest.toml: profile.base.overrides filter = \"all()\" retries = 3",
        )
    }), "{findings:?}");
    Ok(())
}

#[test]
fn inherited_flaky_policy_with_ci_retries_requires_new_helper_floor() -> TestResult {
    let config = "[profile.default]\nflaky-result = \"fail\"\n\n[profile.ci]\nretries = 2\n";
    let findings = named(&[(NEXTEST, config)], false)?;
    assert!(findings.iter().any(|finding| {
        finding.starts_with(
            ".config/nextest.toml: profile.ci retries = 2 flaky-result = \"fail\"",
        )
    }), "{findings:?}");
    for (version, refused) in [("0.1.125", true), ("0.1.126", false)] {
        let mut repo = view(&["Cargo.toml"], None)?;
        pin_helper(&mut repo, version)?;
        let path = crate::facts::path(NEXTEST)?;
        repo.tracked_paths.insert(path.clone());
        repo.files.insert(path, config.as_bytes().to_vec());
        let error = workflow(&repo).err().map(|error| format!("{error:?}"));
        assert_eq!(
            error
                .as_deref()
                .is_some_and(|error| error.contains("NextestWeakeningHelperTooOld")),
            refused,
            "{version}: {error:?}"
        );
    }
    Ok(())
}
