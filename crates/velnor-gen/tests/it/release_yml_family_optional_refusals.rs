// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use velnor_gen::GenerateError;
use velnor_release::{CheckProblem, FamilyError, ReleaseError};

use crate::release_family_fixture::{generate, refused};
use crate::release_fixture::steps;
use crate::release_yml_binaries::job;
use crate::release_yml_family_optional::{
    APP_MACOS, BINARY, HEAD, OPTIONAL_HELPER, config, rendered,
};
use crate::yaml_tree::Node;

type TestResult = Result<(), Box<dyn Error>>;

fn refusal_at(helper: &str, config: &str) -> Result<GenerateError, Box<dyn Error>> {
    match generate(helper, config) {
        Ok(_) => Err("the configuration was accepted".into()),
        Err(error) => match error.downcast::<GenerateError>() {
            Ok(error) => Ok(*error),
            Err(other) => Err(other),
        },
    }
}

#[test]
fn optional_platforms_need_a_helper_that_publishes_optional_files() -> TestResult {
    let error = refusal_at("0.1.108", &config())?;
    assert!(
        matches!(
            error,
            GenerateError::ConfigKeyHelperTooOld {
                key: "binaries.optional_platforms",
                ..
            }
        ),
        "{error}"
    );
    assert!(error.to_string().contains("pin-helper 0.1.110"), "{error}");
    generate(OPTIONAL_HELPER, &config())?;
    Ok(())
}

#[test]
fn a_publish_check_cannot_require_an_optional_artifact() -> TestResult {
    let checks = "[[checks]]\nname = \"qualify\"\nrun = \"x\"\nbefore = \"publish\"\nartifacts = [\"app-macos-arm64\"]\n";
    let error = refusal_at(OPTIONAL_HELPER, &format!("{HEAD}{BINARY}{checks}"))?;
    assert!(
        matches!(
            &error,
            GenerateError::Release(ReleaseError::InvalidCheck(name, CheckProblem::OptionalArtifact(artifact)))
                if name == "qualify" && artifact == "app-macos-arm64"
        ),
        "{error}"
    );
    Ok(())
}

#[test]
fn an_optional_build_is_verified_when_the_checksums_list_it_not_when_it_downloaded() -> TestResult {
    let tree = rendered()?;
    let verify = job(&tree, "verify-family")?;
    let name = format!("Verify the build provenance of {APP_MACOS}");
    let step = steps(verify)
        .iter()
        .find(|step| step.get("name").and_then(Node::text) == Some(name.as_str()))
        .ok_or("no provenance step for the optional build")?;
    assert!(step.get("if").is_none(), "{step:?}");
    Ok(())
}

fn family_error(config: &str) -> Result<FamilyError, Box<dyn Error>> {
    match refused(config)? {
        GenerateError::Release(ReleaseError::Family(error)) => Ok(error),
        other => Err(format!("unexpected error: {other}").into()),
    }
}

#[test]
fn an_optional_platform_must_be_built_and_a_binary_keeps_one_required_platform() -> TestResult {
    let one = |platforms: &str, optional: &str| {
        format!(
            "{HEAD}[[binaries]]\npackage = \"app\"\nplatforms = {platforms}\noptional_platforms = {optional}\n"
        )
    };
    assert_eq!(
        family_error(&one("[\"linux-x64\"]", "[\"macos-arm64\"]"))?,
        FamilyError::OptionalPlatformNotBuilt {
            package: "app".to_owned(),
            platform: "macos-arm64"
        }
    );
    assert_eq!(
        family_error(&one("[\"macos-arm64\"]", "[\"macos-arm64\"]"))?,
        FamilyError::EveryPlatformOptional {
            package: "app".to_owned()
        }
    );
    assert!(matches!(
        refused(&one("[\"linux-x64\"]", "[\"haiku\"]"))?,
        GenerateError::Release(ReleaseError::UnknownPlatform { .. })
    ));
    Ok(())
}

#[test]
fn an_optional_platform_needs_the_family_and_an_asset_name_without_a_version() -> TestResult {
    assert_eq!(
        family_error(
            "[[binaries]]\npackage = \"app\"\nplatforms = [\"linux-x64\", \"macos-arm64\"]\noptional_platforms = [\"macos-arm64\"]\n"
        )?,
        FamilyError::NeedsFamilyTag {
            key: "optional_platforms"
        }
    );
    let versioned = format!(
        "{HEAD}[[binaries]]\npackage = \"app\"\nasset_name = \"{{{{ bin }}}}-{{{{ version }}}}-{{{{ target }}}}\"\nplatforms = [\"linux-x64\", \"macos-arm64\"]\noptional_platforms = [\"macos-arm64\"]\n"
    );
    assert_eq!(
        family_error(&versioned)?,
        FamilyError::OptionalPlatformVersionedName {
            package: "app".to_owned()
        }
    );
    Ok(())
}
