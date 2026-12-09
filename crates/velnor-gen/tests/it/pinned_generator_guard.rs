// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::Path;

use serde_json::{Value, json};

use crate::facts::TestResult;
use crate::yaml_tree::document;

const JOB: &str = "pinned-generator";
const VERIFY: &str = "\"$RUNNER_TEMP/velnor-gen\" --root . check --verify-release";

/// What keeps the pinned-generator job from running the pinned check on every pull request and
/// merge group. The job is not a required status check (Required lives in ci.yml), so this
/// pins the job's shape only.
pub(crate) fn pinned_generator_gaps(workflow: &Value) -> Vec<String> {
    let mut gaps = Vec::new();
    let job = &workflow["jobs"][JOB];
    if !job.is_object() {
        return vec![format!("job {JOB} is missing")];
    }
    for key in ["if", "continue-on-error"] {
        if !job[key].is_null() {
            gaps.push(format!("the job sets {key}"));
        }
    }
    let steps = job["steps"].as_array().map_or(&[][..], Vec::as_slice);
    for (index, step) in steps.iter().enumerate() {
        for key in ["if", "continue-on-error"] {
            if !step[key].is_null() {
                gaps.push(format!("step {index} sets {key}"));
            }
        }
    }
    if job["permissions"] != json!({"contents": "read"}) {
        gaps.push("the job permissions are not exactly contents: read".into());
    }
    for event in ["pull_request", "merge_group"] {
        if !workflow["on"].as_object().is_some_and(|on| on.contains_key(event)) {
            gaps.push(format!("the workflow does not run on {event}"));
        }
    }
    let ordered = steps.iter().filter_map(|step| step["run"].as_str()).any(|run| {
        let find = |needle: &str| run.find(needle);
        matches!(
            (find("sha256sum --check"), find("tar -xzf"), find(VERIFY)),
            (Some(check), Some(untar), Some(verify)) if check < untar && untar < verify
        )
    });
    if !ordered {
        gaps.push(format!("no step checks the digest, extracts, then runs {VERIFY}"));
    }
    gaps
}

pub(crate) fn committed() -> Result<String, std::io::Error> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    fs::read_to_string(root.join(".github/workflows/repository-checks.yml"))
}

#[test]
fn the_pinned_generator_guard_names_each_weakening() -> TestResult {
    let text = committed()?;
    assert_eq!(pinned_generator_gaps(&document(&text)?), Vec::<String>::new());
    let weakenings = [
        ("job continue-on-error", "    timeout-minutes: 10\n", "    timeout-minutes: 10\n    continue-on-error: true\n", "the job sets continue-on-error"),
        ("step continue-on-error", "      - name: Checkout\n        uses:", "      - name: Checkout\n        continue-on-error: true\n        uses:", "step 0 sets continue-on-error"),
        ("job if", "    timeout-minutes: 10\n", "    timeout-minutes: 10\n    if: always()\n", "the job sets if"),
        ("drop --verify-release", " --verify-release", "", "no step checks the digest"),
        ("drop merge_group", "\n  merge_group:\n", "\n", "does not run on merge_group"),
        ("drop pull_request", "  pull_request:\n    types:", "  pull_requested:\n    types:", "does not run on pull_request"),
        ("verify before the digest", "sha256sum --check --status", "true", "no step checks the digest"),
    ];
    for (name, from, to, expected) in weakenings {
        assert!(text.contains(from), "{name}: site missing");
        let gaps = pinned_generator_gaps(&document(&text.replacen(from, to, 1))?);
        assert!(gaps.iter().any(|gap| gap.contains(expected)), "{name}: {gaps:?}");
    }
    Ok(())
}
