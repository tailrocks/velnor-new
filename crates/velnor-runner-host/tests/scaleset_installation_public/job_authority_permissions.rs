// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use velnor_runner_host::{HostError, WorkflowEvent, build_job_authority_policy_json};

use super::inventory_fixture::{
    TestInventoryContext, inventory_json_from, inventory_json_of, workflows_of,
};
use super::{SOURCE_SHA, TestResult, sample_connection};

fn policy_of(permission: &'static str, workflows: usize, jobs: usize) -> Result<String, HostError> {
    let connection =
        sample_connection(vec![WorkflowEvent::Push], Vec::new()).map_err(|_| HostError::Config)?;
    let inventory = inventory_json_of(
        &[TestInventoryContext {
            event: "push",
            branch_filters: vec!["main"],
            tag_filters: Vec::new(),
            pull_request_base_branches: Vec::new(),
        }],
        &BTreeMap::from([(permission, "read")]),
        workflows,
        jobs,
    )
    .map_err(|_| HostError::Config)?;
    build_job_authority_policy_json(&connection, &inventory, SOURCE_SHA, &"d".repeat(64), 1)
}

fn policy(permission: &'static str) -> Result<String, HostError> {
    policy_of(permission, 1, 1)
}

#[test]
fn the_host_admits_exactly_the_scopes_velnor_model_lists() -> TestResult<()> {
    for scope in velnor_model::token_permission_scopes() {
        policy(scope).map_err(|error| format!("the host refused the scope {scope}: {error:?}"))?;
    }
    for scope in ["repository-projects", "no-such-permission"] {
        assert!(
            matches!(policy(scope), Err(HostError::Config)),
            "the host admitted {scope}, which GitHub does not document"
        );
    }
    Ok(())
}

#[test]
fn the_host_workflow_limit_is_the_one_the_generator_applies() -> TestResult<()> {
    let limit = velnor_model::JobAuthorityLimit::Workflows.max();
    policy_of("contents", limit, limit)?;
    assert!(matches!(
        policy_of("contents", limit + 1, limit + 1),
        Err(HostError::Config)
    ));
    Ok(())
}

#[test]
fn the_host_job_limit_is_the_one_the_generator_applies() -> TestResult<()> {
    let limit = velnor_model::JobAuthorityLimit::Jobs.max();
    policy_of("contents", 2, limit)?;
    assert!(matches!(
        policy_of("contents", 2, limit + 1),
        Err(HostError::Config)
    ));
    Ok(())
}

#[test]
fn authority_policy_accepts_workflow_filenames_containing_at_signs() -> TestResult<()> {
    let context = TestInventoryContext {
        event: "push",
        branch_filters: vec!["main"],
        tag_filters: Vec::new(),
        pull_request_base_branches: Vec::new(),
    };
    let mut workflows = workflows_of(
        &[context],
        &BTreeMap::from([("contents", "read")]),
        1,
        1,
    );
    let path = ".github/workflows/release@nightly.yml".to_owned();
    workflows[0].path.clone_from(&path);
    workflows[0].jobs[0].root_path.clone_from(&path);
    workflows[0].jobs[0].workflow_path.clone_from(&path);
    let inventory = inventory_json_from(&workflows)?;
    let connection = sample_connection(vec![WorkflowEvent::Push], Vec::new())?;
    build_job_authority_policy_json(&connection, &inventory, SOURCE_SHA, &"d".repeat(64), 1)?;

    let invalid_path = ".github/workflows/../release.yml".to_owned();
    workflows[0].path.clone_from(&invalid_path);
    workflows[0].jobs[0].root_path.clone_from(&invalid_path);
    workflows[0].jobs[0].workflow_path.clone_from(&invalid_path);
    let invalid_inventory = inventory_json_from(&workflows)?;
    assert!(matches!(
        build_job_authority_policy_json(
            &connection,
            &invalid_inventory,
            SOURCE_SHA,
            &"d".repeat(64),
            1
        ),
        Err(HostError::Config)
    ));
    Ok(())
}
