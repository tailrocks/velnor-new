// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use velnor_gen::{GenerateError, expected_files};
use velnor_model::WORKFLOWS_CONFIG_PATH;

use crate::facts::TestResult;
use crate::private_sources::private_repo;
use crate::private_sources_handoff::HANDOFF_SECTION;

const MIRROR: &str = "[crates_mirror]\nrunner = 'ubuntu-26.04'\nregistry = 'sparse+https://crates-mirror.velnor-system.svc.cluster.local/index/'\ncainfo = '/opt/velnor/crates-mirror/ca-bundle.pem'\n";
const JOB: &str = "timeout_minutes = 5\npermissions = { contents = \"read\" }\n\n[[workflow.job.step]]\nname = \"Step\"\nrun = \"echo ok\"\n";
const HEAD: &str = "[[workflow]]\nfile = \"declared\"\nname = \"Declared\"\n";
const DISPATCH: &str = "\n[workflow.on.workflow_dispatch]\n";

fn refusal(rust_ci: &str, workflows: Option<&str>) -> Result<GenerateError, Box<dyn Error>> {
    let mut repo = private_repo(&["Cargo.toml"], rust_ci, "0.1.126")?;
    if let Some(text) = workflows {
        repo.tracked_paths.insert(WORKFLOWS_CONFIG_PATH);
        repo.files
            .insert(WORKFLOWS_CONFIG_PATH, text.as_bytes().to_vec());
    }
    Ok(expected_files(&repo)
        .err()
        .ok_or("accepted a producer on a self-hosted label")?)
}

fn assert_source(error: &GenerateError, source: &str) {
    assert!(
        error
            .to_string()
            .contains(&format!("{source} declares ubuntu-26.04 self-hosted")),
        "{error}"
    );
}

#[test]
fn rust_ci_runner_and_test_lane_producer_labels_are_refused_when_self_hosted() -> TestResult {
    let box_runner = "runner = 'velnor-box'\nhosted = false\n";
    let lane = "\n[[test_lane]]\nroot = \".\"\nall_features = true\njob = \"parallel\"\nrunner = \"ubuntu-26.04\"\nhosted = false\n";
    for config in [
        format!("runner = 'ubuntu-26.04'\nhosted = false\n{HANDOFF_SECTION}"),
        format!("{box_runner}{HANDOFF_SECTION}{lane}"),
    ] {
        assert_source(&refusal(&config, None)?, "rust-ci.toml");
    }
    let mirror = format!("{box_runner}{HANDOFF_SECTION}{MIRROR}");
    assert!(matches!(refusal(&mirror, None)?, GenerateError::Detect(_)));
    Ok(())
}

#[test]
fn workflows_toml_runner_job_matrix_and_scale_set_labels_are_refused_when_self_hosted() -> TestResult {
    let forms = [
        format!("{HEAD}runner = \"ubuntu-26.04\"\nhosted = false\n{DISPATCH}\n[[workflow.job]]\nid = \"a\"\n{JOB}"),
        format!("{HEAD}{DISPATCH}\n[[workflow.job]]\nid = \"a\"\nrunner = \"ubuntu-26.04\"\nhosted = false\n{JOB}"),
        format!(
            "{HEAD}{DISPATCH}\n[[workflow.job]]\nid = \"a\"\nrunner = \"${{{{ matrix.runner }}}}\"\nrunner_labels = {{ \"ubuntu-26.04\" = false }}\n{JOB}\n[workflow.job.matrix]\naxes = {{ runner = [\"ubuntu-26.04\"] }}\n"
        ),
        format!(
            "{HEAD}hosted_runner = \"ubuntu-slim\"\nscale_set_runner = \"ubuntu-26.04\"\n\n[workflow.on.workflow_dispatch]\n\n[[workflow.on.workflow_dispatch.input]]\nname = \"mode\"\ntype = \"choice\"\noptions = [\"case\"]\ndefault = \"case\"\n\n[[workflow.case]]\nid = \"case\"\ntimeout_minutes = 5\n\n[[workflow.case.step]]\nname = \"Step\"\nrun = \"echo ok\"\n"
        ),
    ];
    for form in &forms {
        assert_source(&refusal(HANDOFF_SECTION, Some(form))?, "workflows.toml");
    }
    Ok(())
}

#[test]
fn workflows_toml_runner_is_checked_with_a_handoff_and_no_private_producer() -> TestResult {
    let config = format!(
        "{HEAD}{DISPATCH}\n[[workflow.job]]\nid = \"a\"\nrunner = \"ubuntu-26.04\"\nhosted = false\n{JOB}"
    );
    let error = refusal(HANDOFF_SECTION, Some(&config))?;
    assert_source(&error, "workflows.toml");
    Ok(())
}

#[test]
fn the_runner_key_accepts_a_label_declared_self_hosted() -> TestResult {
    let section = HANDOFF_SECTION.replace(
        "[private_sources]\n",
        "[private_sources]\nrunner = 'ubuntu-26.04'\n",
    );
    let config = format!("runner = 'ubuntu-26.04'\nhosted = false\n{section}");
    let workflows = format!(
        "{HEAD}{DISPATCH}\n[[workflow.job]]\nid = \"a\"\nrunner = \"ubuntu-26.04\"\nhosted = false\n{JOB}"
    );
    let mut repo = private_repo(&["Cargo.toml"], &config, "0.1.129")?;
    repo.tracked_paths.insert(WORKFLOWS_CONFIG_PATH);
    repo.files
        .insert(WORKFLOWS_CONFIG_PATH, workflows.into_bytes());
    expected_files(&repo)?;
    Ok(())
}
