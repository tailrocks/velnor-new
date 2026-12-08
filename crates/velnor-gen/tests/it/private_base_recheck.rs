// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_gen::{GenerateError, expected_files};
use velnor_model::HelperVersion;

use crate::facts::{TestResult, path};
use crate::pipeline::workflow;
use crate::private_base_caches::GIT_LOCK;
use crate::private_sources::{jobs, private_repo};
use crate::private_sources_handoff::HANDOFF_SECTION;

fn private_consumer(helper: &str) -> Result<velnor_model::RepoView, Box<dyn std::error::Error>> {
    let mut repo = private_repo(&["Cargo.toml"], HANDOFF_SECTION, helper)?;
    repo.files
        .insert(path("Cargo.lock")?, GIT_LOCK.as_bytes().to_vec());
    Ok(repo)
}

#[test]
fn each_private_cache_save_has_a_fresh_anonymous_visibility_check() -> TestResult {
    let text = workflow(&private_consumer("0.1.126")?)?;
    let mut saves = 0;
    for job in jobs(&text)? {
        let steps = job["steps"].as_array().ok_or("steps missing")?;
        for (index, save) in steps.iter().enumerate().filter(|(_, step)| {
            step["uses"]
                .as_str()
                .is_some_and(|uses| uses.starts_with("actions/cache/save@"))
                && step["with"]["key"]
                    .as_str()
                    .is_some_and(|key| key.starts_with("velnor-private-"))
        }) {
            saves += 1;
            let recheck = index
                .checked_sub(1)
                .and_then(|previous| steps.get(previous))
                .ok_or("private save has no preceding recheck")?;
            let id = recheck["id"].as_str().ok_or("recheck has no id")?;
            assert_eq!(
                recheck["run"],
                "velnor-ci cache private-recheck",
                "{recheck}"
            );
            assert_eq!(recheck["env"]["VELNOR_API_URL"], "${{ github.api_url }}");
            assert!(recheck["env"]["GITHUB_TOKEN"].is_null(), "{recheck}");
            assert!(
                save["if"]
                    .as_str()
                    .is_some_and(|condition| condition.contains(&format!(
                        "steps.{id}.outputs.not_public == 'true'"
                    ))),
                "{save}"
            );
        }
    }
    assert_eq!(saves, 2);
    Ok(())
}

#[test]
fn private_base_cache_saves_require_the_recheck_helper_gate() -> TestResult {
    let below = private_consumer("0.1.125")?;
    let expected = HelperVersion::new("0.1.125")?;
    assert!(matches!(
        expected_files(&below),
        Err(GenerateError::PrivateCacheRecheckHelperTooOld(version))
            if version == expected
    ));
    assert!(expected_files(&private_consumer("0.1.126")?).is_ok());
    Ok(())
}
