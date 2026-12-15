// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::facts::{TestResult, path};
use crate::pipeline::workflow;
use crate::private_base_caches::GIT_LOCK;
use crate::private_sources::{jobs, private_repo, section_at};

fn private_consumer(helper: &str) -> Result<velnor_model::RepoView, Box<dyn std::error::Error>> {
    let mut repo = private_repo(&["Cargo.toml"], section_at(helper), helper)?;
    repo.files
        .insert(path("Cargo.lock")?, GIT_LOCK.as_bytes().to_vec());
    Ok(repo)
}

#[test]
fn each_private_cache_save_has_a_fresh_anonymous_visibility_check() -> TestResult {
    let text = workflow(&private_consumer("0.1.135")?)?;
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
fn a_helper_below_the_recheck_floor_restores_private_base_caches_without_saving() -> TestResult {
    for helper in ["0.1.112", "0.1.125", "0.1.128", "0.1.132", "0.1.134"] {
        let text = workflow(&private_consumer(helper)?)?;
        let mut restores = 0;
        for job in jobs(&text)? {
            let steps = job["steps"].as_array().ok_or("steps missing")?;
            for step in steps {
                let key = step["with"]["key"].as_str().unwrap_or_default();
                if step["uses"].as_str().is_some_and(|uses| uses.starts_with("actions/cache/save@")) {
                    assert!(!key.starts_with("velnor-private-"), "{helper}: {step}");
                }
                if step["uses"].as_str().is_some_and(|uses| uses.starts_with("actions/cache/restore@"))
                    && key.starts_with("velnor-private-")
                {
                    restores += 1;
                    let condition = step["if"].as_str().ok_or("private restore has no privacy condition")?;
                    assert!(condition.contains("steps.private_repo.outputs.private == 'true'"), "{helper}: {step}");
                    assert!(condition.contains("github.event.pull_request.head.repo.full_name == github.repository"), "{helper}: {step}");
                }
            }
        }
        let expected = if matches!(helper, "0.1.112" | "0.1.125") { 2 } else { 3 };
        assert_eq!(restores, expected, "{helper}: {text}");
        assert!(text.contains("velnor-private-src-"), "{helper}: {text}");
        assert!(text.contains("velnor-private-tgt-"), "{helper}: {text}");
        assert!(!text.contains("private-recheck"), "{helper}");
    }
    Ok(())
}
