// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::error::Error;

use serde_json::{Map, Value};
use velnor_model::{JOB_AUTHORITY_CONFIG_PATH, RepoPath, RepoView};

use super::job_authority_inventory::{CI, enabled_at};
use crate::private_sources_handoff::HANDOFF_SECTION;
use crate::trusted_events::{Event, FORK, REPOSITORY, runs_on};
use crate::yaml_tree::document;

pub(super) const ROUTED: &str = ".github/workflows/routed.yml";
pub(super) const COVERED: &str = ".github/workflows/covered.yml";
pub(super) const MAC: &str = "velnor-mac";
pub(super) const HOSTED: &str = "ubuntu-26.04";
pub(super) const CONFIG: &str =
    "runner = 'velnor-mac'\nhosted = false\npr_ci = 'label'\ncleanup_runner = 'ubuntu-26.04'\n";
pub(super) const HELPER: &str = "0.1.126";

const EVERY_EVENT: &str = "[workflow.on]\nschedule = [\"23 4 * * 1\"]\nmerge_group = true\n\n[workflow.on.push]\nbranches = [\"main\"]\n\n[workflow.on.pull_request]\ntypes = [\"opened\", \"synchronize\"]\n\n[workflow.on.workflow_dispatch]\n";
const ADMITTED_ONLY: &str = "[workflow.on]\nmerge_group = true\n\n[workflow.on.push]\nbranches = [\"main\"]\n\n[workflow.on.pull_request]\ntypes = [\"opened\", \"synchronize\"]\n";

const JOBS: &str = r#"
[[workflow.job]]
id = "plain"
permissions = { contents = "read" }

[[workflow.job.step]]
name = "Plain"
run = "echo ok"

[[workflow.job]]
id = "writer"
permissions = { contents = "write" }

[[workflow.job.step]]
name = "Write"
run = "echo ok"

[[workflow.job]]
id = "gated"
environment = "preview"
permissions = { contents = "read" }

[[workflow.job.step]]
name = "Gate"
run = "echo ok"

[[workflow.job]]
id = "docker"
runner = "ubuntu-26.04"
hosted = true
permissions = { contents = "read" }

[[workflow.job.step]]
name = "Docker"
run = "echo ok"
"#;

pub(super) fn declared(file: &str, runner: &str, hosted: bool, every_event: bool) -> String {
    let on = if every_event {
        EVERY_EVENT
    } else {
        ADMITTED_ONLY
    };
    format!(
        "[[workflow]]\nfile = \"{file}\"\nname = \"{file}\"\nrunner = \"{runner}\"\nhosted = {hosted}\n\n{on}{JOBS}\n"
    )
}

pub(super) fn rust_ci(top: &str, opt_in: bool) -> String {
    let key = if opt_in {
        "\n[ci]\nroute_by_job_authority = true\n"
    } else {
        ""
    };
    format!("{CONFIG}{top}\n{HANDOFF_SECTION}{key}")
}

pub(super) fn public_view() -> Result<RepoView, Box<dyn Error>> {
    enabled_at(
        HELPER,
        &format!("{CONFIG}\n[ci]\nroute_by_job_authority = true\n"),
        Some(&declared("routed", MAC, false, true)),
        &[CI, ROUTED],
    )
}

pub(super) fn mixed_view() -> Result<RepoView, Box<dyn Error>> {
    enabled_at(
        HELPER,
        &format!(
            "{CONFIG}\n[[test_lane]]\nroot = \".\"\nall_features = true\njob = \"parallel\"\nrunner = \"ubuntu-26.04\"\nhosted = true\n\n[ci]\nroute_by_job_authority = true\n"
        ),
        Some(&declared("routed", MAC, false, true)),
        &[CI, ROUTED],
    )
}

pub(super) fn routed_view() -> Result<RepoView, Box<dyn Error>> {
    enabled_at(
        HELPER,
        &rust_ci("", true),
        Some(&declared("routed", MAC, false, true)),
        &[CI, ROUTED],
    )
}

pub(super) fn without_authority(view: &RepoView) -> RepoView {
    let mut plain = view.clone();
    plain.files.remove(&JOB_AUTHORITY_CONFIG_PATH);
    plain.tracked_paths.remove(&JOB_AUTHORITY_CONFIG_PATH);
    plain
}

fn event(name: &'static str, head: Option<&'static str>) -> Event {
    Event {
        name,
        git_ref: "refs/heads/main",
        head_repository: head,
        default_branch: Some("main"),
        ref_protected: true,
        fork_run: false,
        merge_group_head_ref: None,
        merge_group_head_sha: None,
        sha: None,
    }
}

pub(super) fn cells() -> Vec<(&'static str, Event, &'static str)> {
    vec![
        (
            "same-repository pull request",
            event("pull_request", Some(REPOSITORY)),
            MAC,
        ),
        (
            "fork pull request",
            event("pull_request", Some(FORK)),
            HOSTED,
        ),
        ("deleted fork", event("pull_request", None), HOSTED),
        ("push", event("push", None), MAC),
        ("merge_group", event("merge_group", None), MAC),
        ("schedule", event("schedule", None), HOSTED),
        (
            "workflow_dispatch",
            event("workflow_dispatch", None),
            HOSTED,
        ),
        (
            "pull_request_target",
            event("pull_request_target", Some(REPOSITORY)),
            HOSTED,
        ),
        ("workflow_run", event("workflow_run", None), HOSTED),
        (
            "fork workflow_run",
            Event {
                fork_run: true,
                ..event("workflow_run", None)
            },
            HOSTED,
        ),
        ("release", event("release", None), HOSTED),
    ]
}

pub(super) fn jobs_of(
    files: &BTreeMap<RepoPath, String>,
    path: &str,
) -> Result<Map<String, Value>, Box<dyn Error>> {
    let text = files.get(&RepoPath::new(path)?).ok_or("no such workflow")?;
    let workflow = document(text)?;
    Ok(workflow["jobs"].as_object().ok_or("no jobs")?.clone())
}

pub(super) fn is_plain(job: &Value) -> bool {
    job["runs-on"]
        .as_str()
        .is_some_and(|label| !label.contains("${{"))
}

pub(super) fn route(job: &Value, event: &Event) -> Result<String, Box<dyn Error>> {
    let label = job["runs-on"].as_str().ok_or("runs-on is not a string")?;
    match label
        .strip_prefix("${{ ")
        .and_then(|rest| rest.strip_suffix(" }}"))
    {
        Some(expression) => Ok(runs_on(expression, event, &[])?),
        None => Ok(label.to_owned()),
    }
}

pub(super) fn reads_a_secret(job: &Value) -> bool {
    job.to_string().contains("secrets.")
}
