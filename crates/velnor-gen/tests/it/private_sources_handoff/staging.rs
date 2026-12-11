// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use serde_json::Value;

use super::{
    ASSET, HANDOFF_SECTION, PRODUCER, ci, consumers, image_with_assets, release, runs, steps,
};
use crate::facts::TestResult;
use crate::token_identity::is_revoke_form;

fn asset_step(step: &Value) -> Result<usize, Box<dyn Error>> {
    let condition = step["if"].as_str().unwrap_or_default();
    let id = step["id"].as_str().unwrap_or_default();
    let name = step["name"].as_str().unwrap_or_default();
    let needs: &[&str] = if id == "release-assets-token" {
        &["allowed == 'true'", "cache-hit != 'true'"]
    } else if id == "release-assets-check" {
        &["merge_group"]
    } else if name.starts_with("Save the verified release asset") {
        &[
            "steps.private_repo.outputs.private == 'true'",
            "steps.release-assets-fetch.outcome == 'success'",
            "github.event.repository.default_branch",
            "github.event_name == 'push'",
        ]
    } else if id.starts_with("release-asset-") {
        &["steps.private_repo.outputs.private == 'true'"]
    } else {
        return Ok(0);
    };
    for wanted in needs {
        if !condition.contains(wanted) {
            return Err(format!("{name}: {wanted} is missing from {condition:?}").into());
        }
    }
    Ok(1)
}

#[test]
fn the_private_sources_job_fetches_only_with_a_token_and_stages_by_selection() -> TestResult {
    let config = format!("{HANDOFF_SECTION}{ASSET}");
    let trees = [
        ci(&["Cargo.toml", "tools/Cargo.toml"], &config)?,
        release(&config)?,
        image_with_assets()?,
    ];
    for (index, tree) in trees.iter().enumerate() {
        let producer = &tree["jobs"][PRODUCER];
        let (mut fetched, mut asset_steps) = (0, 0);
        let mut staged: Vec<String> = Vec::new();
        for step in steps(producer) {
            let run = step["run"].as_str().unwrap_or_default();
            let condition = step["if"].as_str().unwrap_or_default();
            asset_steps += asset_step(step)?;
            if run.contains("sources stage ") {
                let arguments: Vec<&str> = run.split_whitespace().collect();
                let job_key = arguments
                    .windows(2)
                    .find(|arguments| arguments[0] == "--job-key")
                    .map(|arguments| arguments[1])
                    .ok_or("sources stage has no --job-key")?;
                let expects_empty = !steps(&tree["jobs"][job_key]).iter().any(|step| {
                    step["id"].as_str().is_some_and(|id| id.starts_with("sources_"))
                        && step["uses"]
                            .as_str()
                            .is_some_and(|uses| uses.starts_with("actions/cache/restore@"))
                });
                assert_eq!(
                    arguments.iter().filter(|arg| **arg == "--empty").count(),
                    usize::from(expects_empty),
                    "{run}"
                );
                staged.push(job_key.to_owned());
                assert!(!condition.contains(".outputs.token"), "{condition}");
            } else if run.contains("fetch-assets") {
                assert!(
                    is_revoke_form(condition)
                        || (condition.contains(".outputs.token == ''") && condition.contains("cache-hit")),
                    "{condition}"
                );
            } else if run.contains("fetch ") {
                fetched += 1;
                assert!(is_revoke_form(condition), "{run}: {condition}");
            }
            if run.contains("sources seal ") {
                assert_eq!(condition, "${{ !cancelled() }}");
            }
        }
        staged.sort();
        let mut expected: Vec<String> = consumers(tree)
            .into_iter()
            .filter(|(_, job)| steps(job).iter().any(|step| runs(step, "fetch --anonymous")))
            .map(|(id, _)| id.to_owned())
            .collect();
        expected.sort();
        assert_eq!(staged, expected, "{producer}");
        assert!(fetched >= 1, "{producer}");
        assert_eq!(asset_steps > 0, index == 0, "{producer}");
        assert!(producer["name"].is_null(), "{producer}");
    }
    assert_eq!(trees[0]["jobs"][PRODUCER]["cache-mode"], "write");
    Ok(())
}
