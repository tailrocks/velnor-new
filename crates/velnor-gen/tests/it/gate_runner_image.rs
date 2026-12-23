// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use velnor_gen::{GenerateError, expected_files};
use velnor_model::{RepoPath, WORKFLOW_PATH};
use velnor_rust::{LOCK_PATH, pin_lock};

use crate::facts::TestResult;
use crate::gate_runner::{GATE_SET, declared, repinned};
use crate::golden::{load, samples};
use crate::lock::{COMMIT_FILE, SUMS};
use crate::yaml_tree::document;

#[test]
fn no_image_job_takes_the_gate_runner() -> TestResult {
    let view = repinned(
        load(&samples().join("image-plain"))?,
        Some(declared(GATE_SET)),
    )?;
    let generated = expected_files(&view).map_err(|error| error.to_string())?;
    let text = generated
        .get(&RepoPath::new(".github/workflows/image.yml")?)
        .ok_or("no image.yml")?;
    let parsed = document(text)?;
    let jobs = parsed["jobs"].as_object().ok_or("no jobs")?;
    assert!(!jobs.is_empty());
    for (id, job) in jobs {
        let on = job["runs-on"].as_str().unwrap_or_default();
        assert!(!on.contains(GATE_SET), "{id}: {on}");
    }
    Ok(())
}

const SMALL: &str = "ubuntu-26.04-scale-set-small";
const ACTIONS: [&str; 2] = [
    "tailrocks/velnor-new/actions/setup-velnor@",
    "actions/upload-artifact@",
];
const FIXED: [&str; 3] = [
    "eval \"$VELNOR_HELPER_INSTALL_TOOLS\"",
    "eval \"$VELNOR_HELPER_INSTALL_LAUNCHER\"",
    "false",
];
const COMMANDS: [&str; 4] = [
    ". \"$VELNOR_EXEC\" image ",
    "echo \"::error title=Image::",
    "[[ \"$REF_NAME\" =~ ^plain-svc-v",
    "echo \"version=${REF_NAME#plain-svc-v}\" >> \"$GITHUB_OUTPUT\"",
];
const SEPARATORS: [&str; 6] = [";", "&", "|", "$(", "`", "\n"];

fn allowed(step: &serde_json::Value) -> bool {
    match (step["uses"].as_str(), step["run"].as_str()) {
        (Some(uses), None) => ACTIONS.iter().any(|action| uses.starts_with(action)),
        (None, Some(run)) if FIXED.contains(&run) => true,
        (None, Some(run)) => {
            COMMANDS.iter().any(|command| run.starts_with(command))
                && !SEPARATORS.iter().any(|separator| run.contains(separator))
        }
        _ => false,
    }
}

fn pinned_image() -> String {
    format!(
        "[image.pinned]\nsource_sha = \"{}\"\ncheckout_sha = \"{}\"\ntree_sha = \"{}\"\npull_request = 192\nimage_run = 123\nci_run = 124\nartifact_id = 125\nartifact_sha256 = \"{}\"\nbinary_sha256 = \"{}\"\n\n[[image.registry]]",
        "1".repeat(40),
        "2".repeat(40),
        "3".repeat(40),
        "a".repeat(64),
        "b".repeat(64)
    )
}

fn shared_with_control(
    pin: &str,
) -> Result<Result<BTreeMap<RepoPath, String>, GenerateError>, Box<dyn std::error::Error>> {
    let mut view = repinned(load(&samples().join("image-plain"))?, Some(declared(SMALL)))?;
    let path = RepoPath::new(".velnor/rust-ci.toml")?;
    let text = String::from_utf8(view.files.get(&path).ok_or("no rust-ci.toml")?.clone())?;
    let shared = text
        .replace(
            "pr_build = \"always\"",
            &format!("pr_build = \"inputs\"\ncontrol_runner = \"{SMALL}\""),
        )
        .replace("attestations = false", "attestations = true")
        .replace("[[image.registry]]", &pinned_image());
    view.files.insert(path, shared.into_bytes());
    view.files.insert(
        LOCK_PATH,
        pin_lock(pin, COMMIT_FILE, SUMS, None)?.into_bytes(),
    );
    Ok(expected_files(&view))
}

#[test]
fn the_gate_shares_the_control_runner_whose_jobs_run_no_repository_code() -> TestResult {
    let generated = shared_with_control("0.1.142")?.map_err(|error| error.to_string())?;
    let ci = document(generated.get(&WORKFLOW_PATH).ok_or("no ci.yml")?)?;
    let required = ci["jobs"]["required"]["runs-on"].as_str().unwrap_or_default();
    assert!(required.contains(SMALL), "{required}");
    let image = document(
        generated
            .get(&RepoPath::new(".github/workflows/image.yml")?)
            .ok_or("no image.yml")?,
    )?;
    let mut on_small = Vec::new();
    for (id, job) in image["jobs"].as_object().ok_or("no jobs")? {
        if !job["runs-on"].as_str().unwrap_or_default().contains(SMALL) {
            continue;
        }
        on_small.push(id.as_str());
        for step in job["steps"].as_array().ok_or("no steps")? {
            assert!(allowed(step), "{id}: {step}");
        }
    }
    on_small.sort_unstable();
    assert_eq!(
        on_small,
        [
            "image-changes",
            "image-gate",
            "image-plain-svc-authority",
            "image-plain-svc-pinned-verify"
        ]
    );
    Ok(())
}

#[test]
fn a_helper_that_refuses_the_shared_pool_at_run_time_cannot_be_pinned() -> TestResult {
    let error = shared_with_control("0.1.141")?
        .err()
        .ok_or("0.1.141 was accepted")?;
    assert!(
        matches!(error, GenerateError::GateSharesControlHelperTooOld(_)),
        "{error}"
    );
    assert!(error.to_string().contains("pin-helper 0.1.142"), "{error}");
    Ok(())
}
