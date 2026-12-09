// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_gen::{GenerateError, expected_files};
use velnor_model::{HelperVersion, RepoPath, RepoView};

use crate::facts::TestResult;
use crate::image_workflow::sample;
use crate::pipeline::pin_helper;
use crate::private_sources::{SECTION, private_repo};
use crate::private_sources_handoff::HANDOFF_SECTION;

const ROOTS: &[&str] = &["Cargo.toml", "tools/Cargo.toml"];
const SHA: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const FLOOR: &str = "0.1.112";
const BELOW: [&str; 6] = ["0.1.81", "0.1.87", "0.1.88", "0.1.109", "0.1.110", "0.1.111"];

fn assets() -> String {
    format!(
        "[[release_assets]]\nrepo = 'acme/fixtures'\ntag = 'fixtures-2026.11.1'\nasset = 'dataset.tar.zst'\nsha256 = '{SHA}'\ndest = 'tests/fixtures/dataset'\n"
    )
}

fn outcome(repo: &RepoView) -> Result<(), GenerateError> {
    expected_files(repo).map(|_| ())
}

fn too_old(version: &str) -> Result<HelperVersion, Box<dyn std::error::Error>> {
    Ok(HelperVersion::new(version)?)
}

#[test]
fn private_sources_ci_below_the_mint_floor_is_refused_with_or_without_release_assets() -> TestResult
{
    let with_assets = format!("{HANDOFF_SECTION}{}", assets());
    for helper in BELOW {
        for config in [SECTION, with_assets.as_str()] {
            let repo = private_repo(ROOTS, config, helper)?;
            assert_eq!(
                outcome(&repo),
                Err(GenerateError::PrivateSourcesHelperTooOld(too_old(helper)?)),
                "{helper}"
            );
        }
    }
    Ok(())
}

#[test]
fn private_sources_ci_at_the_mint_floor_is_generated() -> TestResult {
    assert_eq!(outcome(&private_repo(ROOTS, SECTION, FLOOR)?), Ok(()));
    Ok(())
}

#[test]
fn release_asset_saves_recheck_only_when_the_helper_supports_it() -> TestResult {
    for helper in ["0.1.112", "0.1.125"] {
        let config = format!("{SECTION}{}", assets());
        let files = expected_files(&private_repo(ROOTS, &config, helper)?)?;
        let workflow = files
            .get(&RepoPath::new(".github/workflows/ci.yml")?)
            .ok_or("no workflow")?;
        assert!(!workflow.contains("private-recheck"), "{helper}: {workflow}");
    }
    let config = format!("{HANDOFF_SECTION}{}", assets());
    let files = expected_files(&private_repo(ROOTS, &config, "0.1.128")?)?;
    let workflow = files
        .get(&RepoPath::new(".github/workflows/ci.yml")?)
        .ok_or("no workflow")?;
    assert!(workflow.contains("private-recheck"), "{workflow}");
    Ok(())
}

#[test]
fn a_helper_below_the_mint_floor_is_generated_when_the_repository_has_no_private_sources()
-> TestResult {
    for helper in BELOW {
        assert_eq!(outcome(&private_repo(ROOTS, "", helper)?), Ok(()), "{helper}");
    }
    Ok(())
}

#[test]
fn a_private_image_build_below_the_mint_floor_is_refused() -> TestResult {
    let mut repo = sample("image-ghcr")?;
    pin_helper(&mut repo, "0.1.111")?;
    assert_eq!(
        outcome(&repo),
        Err(GenerateError::PrivateSourcesHelperTooOld(too_old("0.1.111")?))
    );
    Ok(())
}

#[test]
fn a_private_image_build_mints_its_token_with_the_helper_and_renders_no_app_token_action()
-> TestResult {
    let files = expected_files(&sample("image-ghcr")?)?;
    let image = files
        .get(&RepoPath::new(".github/workflows/image.yml")?)
        .ok_or("no image workflow")?;
    assert!(image.contains(" app-token --owner=acme --repository=shared-proto"), "{image}");
    assert!(!image.contains("create-github-app-token"), "{image}");
    Ok(())
}
