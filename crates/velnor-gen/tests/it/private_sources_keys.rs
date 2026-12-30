// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use velnor_model::helper_gates::PRIVATE_HANDOFF_HELPER;
use velnor_gen::{GenerateError, PrivateSourcesRefusal, check_config_keys};
use velnor_model::{HelperVersion, RepoView};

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
fn private_sources_handoff_requires_its_helper_floor() -> TestResult {
    let both = format!("{SECTION}{ENVIRONMENT}{SIGNING}");
    let repo = private_repo(&["Cargo.toml"], &both, "0.1.135")?;
    assert!(workflow(&repo).is_ok());
    assert!(check_config_keys(&repo, &HelperVersion::new("0.1.125")?).is_ok());
    assert!(check_config_keys(&repo, &HelperVersion::new("0.1.124")?).is_err());
    let below_handoff = format!("0.1.{}", PRIVATE_HANDOFF_HELPER.patch() - 1);
    refused(&both, &below_handoff, "requires velnor-ci 0.1.126")?;
    Ok(())
}

#[test]
fn private_sources_with_one_key_but_not_the_other_are_refused_naming_the_missing_key() -> TestResult {
    refused(
        &format!("{SECTION}{SIGNING}"),
        "0.1.135",
        "private_sources.environment",
    )?;
    refused(
        &format!("{SECTION}{ENVIRONMENT}"),
        "0.1.135",
        "private_sources.signing_public_key",
    )
}

#[test]
fn private_sources_refuse_a_bad_environment_or_signing_key_naming_the_key() -> TestResult {
    for (environment, signing, key) in [
        ("environment = 'a b'\n", SIGNING, "private_sources.environment"),
        ("environment = ''\n", SIGNING, "private_sources.environment"),
        ("environment = 'images'\n", SIGNING, "private_sources.environment"),
        ("environment = 'Images'\n", SIGNING, "private_sources.environment"),
        (
            ENVIRONMENT,
            "signing_public_key = 'zz'\n",
            "private_sources.signing_public_key",
        ),
    ] {
        refused(
            &format!("{SECTION}{environment}{signing}"),
            "0.1.135",
            key,
        )?;
    }
    Ok(())
}

fn generate_error(repo: &RepoView) -> Result<GenerateError, Box<dyn Error>> {
    let error = workflow(repo).err().ok_or("accepted")?;
    Ok(*error
        .downcast::<GenerateError>()
        .map_err(|_| "not a generate error")?)
}

#[test]
fn private_sources_hold_requires_helper_0_1_144() -> TestResult {
    let both = format!("{SECTION}{ENVIRONMENT}{SIGNING}");
    for hold in ["hold = true\n", "hold = false\n"] {
        let section = format!("{both}{hold}");
        let repo = private_repo(&["Cargo.toml"], &section, "0.1.143")?;
        match generate_error(&repo)? {
            GenerateError::ConfigKeyHelperTooOld {
                key: "private_sources.hold",
                first: (0, 1, 144),
                ..
            } => {}
            other => return Err(format!("unexpected error: {other}").into()),
        }
        let repo = private_repo(&["Cargo.toml"], &section, "0.1.144")?;
        assert!(workflow(&repo).is_ok(), "{hold}");
    }
    Ok(())
}

#[test]
fn private_sources_hold_without_the_handoff_keys_is_refused_naming_the_keys() -> TestResult {
    let section = format!("{SECTION}hold = true\n");
    for helper in ["0.1.126", "0.1.143", "0.1.144"] {
        let repo = private_repo(&["Cargo.toml"], &section, helper)?;
        match generate_error(&repo)? {
            GenerateError::PrivateSources(PrivateSourcesRefusal::HandoffKeys(_)) => {}
            other => return Err(format!("{helper}: unexpected error: {other}").into()),
        }
    }
    Ok(())
}
