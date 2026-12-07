// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::facts::TestResult;
use crate::pipeline::workflow;
use crate::private_sources::{SECTION, private_repo};

const ENVIRONMENT: &str = "environment = 'private-sources'\n";
const SIGNING: &str = "signing_public_key = 'abababababababababababababababababababababababababababababababab'\n";

fn refused(section: &str, helper: &str, wanted: &str) -> TestResult {
    let repo = private_repo(&["Cargo.toml"], section, helper)?;
    let error = workflow(&repo)
        .err()
        .ok_or_else(|| format!("accepted: {section}"))?;
    assert!(error.to_string().contains(wanted), "{wanted}: {error}");
    Ok(())
}

#[test]
fn private_sources_keep_working_without_the_sealed_hand_off_keys() -> TestResult {
    let repo = private_repo(&["Cargo.toml"], SECTION, "0.1.112")?;
    assert!(workflow(&repo).is_ok());
    Ok(())
}

#[test]
fn private_sources_take_both_keys_together_at_the_helper_that_reads_them() -> TestResult {
    let both = format!("{SECTION}{ENVIRONMENT}{SIGNING}");
    let repo = private_repo(&["Cargo.toml"], &both, "0.1.125")?;
    assert!(workflow(&repo).is_ok());
    refused(&both, "0.1.124", "private_sources.environment")
}

#[test]
fn private_sources_with_one_key_but_not_the_other_are_refused_naming_the_missing_key() -> TestResult {
    refused(
        &format!("{SECTION}{SIGNING}"),
        "0.1.125",
        "private_sources.environment",
    )?;
    refused(
        &format!("{SECTION}{ENVIRONMENT}"),
        "0.1.125",
        "private_sources.signing_public_key",
    )
}

#[test]
fn private_sources_refuse_a_bad_environment_or_signing_key_naming_the_key() -> TestResult {
    for (environment, signing, key) in [
        ("environment = 'a b'\n", SIGNING, "private_sources.environment"),
        ("environment = ''\n", SIGNING, "private_sources.environment"),
        (
            ENVIRONMENT,
            "signing_public_key = 'zz'\n",
            "private_sources.signing_public_key",
        ),
    ] {
        refused(
            &format!("{SECTION}{environment}{signing}"),
            "0.1.125",
            key,
        )?;
    }
    Ok(())
}
