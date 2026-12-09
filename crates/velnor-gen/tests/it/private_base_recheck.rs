// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_gen::expected_files;
use sha2::{Digest, Sha256};

use crate::facts::{TestResult, path};
use crate::pipeline::workflow;
use crate::private_base_caches::GIT_LOCK;
use crate::private_sources::{SECTION, jobs, private_repo};
use crate::private_sources_handoff::HANDOFF_SECTION;

fn private_consumer(helper: &str) -> Result<velnor_model::RepoView, Box<dyn std::error::Error>> {
    let section = if helper == "0.1.127" {
        HANDOFF_SECTION
    } else {
        SECTION
    };
    let mut repo = private_repo(&["Cargo.toml"], section, helper)?;
    repo.files
        .insert(path("Cargo.lock")?, GIT_LOCK.as_bytes().to_vec());
    Ok(repo)
}

#[test]
fn each_private_cache_save_has_a_fresh_anonymous_visibility_check() -> TestResult {
    let text = workflow(&private_consumer("0.1.127")?)?;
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
                ". \"$VELNOR_EXEC\" cache private-recheck",
                "{recheck}"
            );
            assert_eq!(recheck["env"]["VELNOR_API_URL"], "${{ github.api_url }}");
            assert_eq!(recheck["env"]["GITHUB_REPOSITORY"], "${{ github.repository }}");
            assert!(recheck["env"]["GITHUB_TOKEN"].is_null(), "{recheck}");
            assert!(
                save["if"]
                    .as_str()
                    .is_some_and(|condition| condition.contains(&format!(
                        "steps.{id}.outputs.not_public == 'true'"
                    ))),
                "{save}"
            );
            assert!(steps.iter().any(|step| {
                step["name"]
                    .as_str()
                    .is_some_and(|name| name.starts_with("Record the ") && name.ends_with(" cache key"))
                    && step["if"].as_str().is_some_and(|condition| {
                        condition.contains(&format!(
                            "steps.{id}.outputs.not_public == 'true'"
                        ))
                    })
            }));
        }
    }
    assert_eq!(saves, 2);
    Ok(())
}

#[test]
fn an_older_helper_keeps_the_main_workflow_without_a_visibility_recheck() -> TestResult {
    let files = expected_files(&private_consumer("0.1.125")?)?;
    let workflow = files
        .get(&path(".github/workflows/ci.yml")?)
        .ok_or("no workflow")?;
    assert!(!workflow.contains("private-recheck"), "{workflow}");
    assert!(!workflow.contains("Recheck that the repository"), "{workflow}");
    let mut fingerprint = String::with_capacity(64);
    for byte in Sha256::digest(workflow.as_bytes()) {
        std::fmt::Write::write_fmt(&mut fingerprint, format_args!("{byte:02x}"))?;
    }
    assert_eq!(
        fingerprint,
        "003e6576218583b77e8f7f409a6ae29b279e2b78463c77a8e7d8afc6da43fff6"
    );
    Ok(())
}
