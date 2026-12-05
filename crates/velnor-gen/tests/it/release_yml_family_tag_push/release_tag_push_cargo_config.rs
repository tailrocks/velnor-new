// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use velnor_gen::expected_files;
use velnor_model::RELEASE_WORKFLOW_PATH;

use crate::golden::{load, samples};
use crate::yaml_tree::document;

type TestResult = Result<(), Box<dyn Error>>;

const RELEASE_APP: &str = "secrets.RELEASE_APP_";

fn runs_cargo(step: &serde_json::Value) -> bool {
    step["run"]
        .as_str()
        .is_some_and(|run| run.split_whitespace().any(|word| word == "cargo"))
}

fn release_jobs(
    sample: &str,
) -> Result<serde_json::Map<String, serde_json::Value>, Box<dyn Error>> {
    let view = load(&samples().join(sample))?;
    let text = expected_files(&view)?
        .remove(&RELEASE_WORKFLOW_PATH)
        .ok_or("no release.yml")?;
    Ok(document(&text)?["jobs"]
        .as_object()
        .ok_or("no jobs")?
        .clone())
}

#[test]
fn no_job_of_a_tag_push_release_holds_the_release_app_token_and_runs_cargo() -> TestResult {
    for sample in [
        "release-bin-family-tools",
        "release-bin-tag-push-cargo-config",
    ] {
        let jobs = release_jobs(sample)?;
        let holders: Vec<&String> = jobs
            .iter()
            .filter(|(_, job)| job.to_string().contains(RELEASE_APP))
            .map(|(id, _)| id)
            .collect();
        assert!(!holders.is_empty(), "{sample}");
        assert!(
            jobs.values().any(|job| job["steps"]
                .as_array()
                .is_some_and(|steps| steps.iter().any(runs_cargo))),
            "{sample}"
        );
        for id in holders {
            let steps = jobs[id]["steps"].as_array().ok_or("no steps")?;
            assert!(!steps.iter().any(runs_cargo), "{sample}: {id}");
        }
    }
    Ok(())
}
