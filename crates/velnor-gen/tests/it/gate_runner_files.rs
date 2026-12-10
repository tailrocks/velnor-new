// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_gen::{GenerateError, expected_files};
use velnor_model::RepoPath;
use velnor_rust::LOCK_PATH;

use crate::declared_fixture::{DECLARED_FILE, JOB, workflow};
use crate::facts::TestResult;
use crate::gate_runner::{GATE, GATE_SET, SCALE_SET, declared};
use crate::release_fixture::{APP, LOCK, release_view};

const ON: &str = "[workflow.on.workflow_dispatch]\n";
const BINARY: &str =
    "[[binaries]]\npackage = \"app\"\nplatforms = [\"linux-x64\", \"macos-arm64\"]\n";
const OTHER_POOL: &str = "velnor-box";

fn gated(release_toml: &str, workflows: Option<&str>) -> Result<velnor_model::RepoView, Box<dyn std::error::Error>> {
    let mut view = release_view(&[APP], Some(release_toml))?;
    view.files
        .insert(LOCK_PATH, LOCK.replace("0.1.81", GATE).into_bytes());
    view.files.insert(
        RepoPath::new(".velnor/rust-ci.toml")?,
        format!("full_run = \"off\"\nrunner = '{SCALE_SET}'\n{}", declared(GATE_SET)).into_bytes(),
    );
    if let Some(text) = workflows {
        view.files.insert(
            RepoPath::new(".velnor/workflows.toml")?,
            text.as_bytes().to_vec(),
        );
    }
    Ok(view)
}

fn check(label: &str) -> String {
    format!("{BINARY}\n[[checks]]\nname = \"Lint\"\nrun = \"bash scripts/lint.sh\"\nruns_on = \"{label}\"\n")
}

fn declared_workflow(label: &str) -> String {
    workflow(&format!("runner = \"{label}\""), ON, JOB)
}

#[test]
fn a_workflow_of_workflows_toml_may_not_run_on_the_gate_runner() -> TestResult {
    let release = format!("{BINARY}\n");
    let control = gated(&release, Some(&declared_workflow(OTHER_POOL)))?;
    expected_files(&control).map_err(|error| format!("{DECLARED_FILE}: {error}"))?;
    let on_gate = gated(&release, Some(&declared_workflow(GATE_SET)))?;
    let error = expected_files(&on_gate).err().ok_or("accepted")?;
    assert!(matches!(error, GenerateError::Workflows(_)), "{error}");
    Ok(())
}

#[test]
fn a_release_check_may_not_run_on_the_gate_runner() -> TestResult {
    let control = gated(&check(OTHER_POOL), None)?;
    expected_files(&control).map_err(|error| error.to_string())?;
    let on_gate = gated(&check(GATE_SET), None)?;
    let error = expected_files(&on_gate).err().ok_or("accepted")?;
    let GenerateError::GateRunnerRunsReleaseCheck(label) = &error else {
        return Err(format!("unexpected error: {error}").into());
    };
    assert_eq!(label, GATE_SET);
    Ok(())
}
