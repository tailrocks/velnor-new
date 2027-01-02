// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use velnor_gen::expected_files;

use super::{ONLY, declared, jobs};
use crate::facts::TestResult;

const RUN_GUARD: &str = "(github.event_name != 'workflow_run' || github.event.workflow_run.head_repository.id == github.event.repository.id)";
const PULL_REQUEST: &str = "!startsWith(github.event_name, 'pull_request') || github.event.pull_request.head.repo.full_name == github.repository";
const MERGE_GROUP: &str = "(github.event_name != 'merge_group' || (startsWith(github.ref, 'refs/heads/gh-readonly-queue/') && github.ref == github.event.merge_group.head_ref && github.sha == github.event.merge_group.head_sha))";
const CALLING: &str = "[[workflow]]\nfile = \"leaf\"\nname = \"Leaf\"\nrunner = \"ubuntu-26.04-scale-set\"\n\n[[workflow.job]]\nid = \"build\"\ntimeout_minutes = 5\npermissions = { contents = \"read\" }\n\n[[workflow.job.step]]\nname = \"Step\"\nrun = \"echo ok\"\n\n[[workflow]]\nfile = \"after\"\nname = \"After\"\nrunner = \"ubuntu-26.04-scale-set\"\n\n[workflow.on.workflow_run]\nworkflows = [\"CI\"]\n\n[[workflow.job]]\nid = \"call\"\nuses = \"leaf\"\npermissions = { contents = \"read\" }\n";
const AFTER: &str = "[[workflow]]\nfile = \"after\"\nname = \"After\"\nrunner = \"ubuntu-26.04-scale-set\"\n\n[workflow.on.workflow_run]\nworkflows = [\"CI\"]\n\n[[workflow.job]]\nid = \"a\"\ntimeout_minutes = 5\npermissions = { contents = \"read\" }\n\n[[workflow.job.step]]\nname = \"Step\"\nrun = \"echo ok\"\n";

fn after_runs_on(config: &str) -> Result<String, Box<dyn Error>> {
    let files = expected_files(&declared(config, AFTER)?)?;
    let job = jobs(&files)?
        .into_iter()
        .find(|(id, _)| id == ".github/workflows/after.yml a")
        .ok_or("no after job")?
        .1;
    Ok(job["runs-on"].as_str().ok_or("no runs-on")?.to_owned())
}

#[test]
fn a_declared_workflow_run_job_names_its_own_repository_in_the_fence() -> TestResult {
    assert_eq!(
        after_runs_on(ONLY)?,
        format!(
            "${{{{ {RUN_GUARD} && ({PULL_REQUEST}) && {MERGE_GROUP} && 'ubuntu-26.04-scale-set' || 'velnor-refused-public-fork' }}}}"
        )
    );
    assert_eq!(
        after_runs_on("runner = 'ubuntu-26.04-scale-set'\n")?,
        format!(
            "${{{{ {RUN_GUARD} && ({PULL_REQUEST}) && {MERGE_GROUP} && 'ubuntu-26.04-scale-set' || 'ubuntu-26.04' }}}}"
        )
    );
    Ok(())
}

#[test]
fn a_workflow_called_from_a_workflow_run_workflow_names_the_run_repository_in_its_fence()
-> TestResult {
    let files = expected_files(&declared(ONLY, CALLING)?)?;
    let jobs = jobs(&files)?;
    let find = |id: &str| {
        jobs.iter()
            .find(|(name, _)| name == id)
            .map(|(_, job)| job)
            .ok_or(format!("no {id} job"))
    };
    let fence = format!("{RUN_GUARD} && ({PULL_REQUEST}) && {MERGE_GROUP}");
    let called = find(".github/workflows/leaf.yml build")?["runs-on"]
        .as_str()
        .ok_or("no runs-on")?;
    assert!(called.contains(&fence), "{called}");
    let call = find(".github/workflows/after.yml call")?["if"]
        .as_str()
        .ok_or("no if")?;
    assert!(call.contains(&fence), "{call}");
    Ok(())
}
