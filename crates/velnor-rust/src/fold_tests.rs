// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use velnor_model::{
    BuildRecord, Gate, GateNeed, JobId, MbxStats, PermissionScope, Permissions, RepoPath, RootSlug,
    RunnerLabel,
};

use super::*;

fn job(permissions: &[(PermissionScope, Access)]) -> Job {
    Job {
        id: JobId::from_static("rust"),
        name: None,
        comment: None,
        needs: Vec::new(),
        when: When::Success,
        pr: PrRun::Always,
        runs_on: RunnerLabel::from_static(velnor_model::RUNNER_X64),
        permissions: Permissions(permissions.iter().copied().collect::<BTreeMap<_, _>>()),
        timeout_minutes: 30,
        gate: None,
        skip_after_merge_group: None,
        reuse: None,
        plan_outputs: Vec::new(),
        group_outputs: Vec::new(),
        reports_ignored: false,
        anchor_key_output: false,
        build_record: BuildRecord::Unrecorded,
        chained_saves: false,
        mbx_stats: MbxStats::Summary,
        selection_name: None,
        machine: None,
        producer: None,
        steps: Vec::new(),
    }
}

const READ: [(PermissionScope, Access); 2] = [
    (PermissionScope::Contents, Access::Read),
    (PermissionScope::Actions, Access::Read),
];

fn gate() -> Gate {
    Gate {
        slug: RootSlug::of(&RepoPath::from_static("Cargo.toml")),
        need: GateNeed::Selected,
        from: PlanFrom::ThisJob,
        packages: Vec::new(),
        unselected: false,
        group: None,
        also: Vec::new(),
    }
}

#[test]
fn a_read_only_host_that_grants_the_scopes_of_the_job_is_shared() {
    let lint = job(&[(PermissionScope::Contents, Access::Read)]);
    assert!(shares(&job(&READ), &lint));
}

#[test]
fn a_host_with_a_write_scope_is_not_shared_even_when_the_job_asks_for_the_same() {
    let write = [
        (PermissionScope::Contents, Access::Read),
        (PermissionScope::Actions, Access::Write),
    ];
    assert!(!shares(&job(&write), &job(&write)));
    assert!(!shares(
        &job(&write),
        &job(&[(PermissionScope::Contents, Access::Read)])
    ));
}

#[test]
fn a_job_that_asks_for_more_than_the_host_grants_is_not_shared() {
    let lint = job(&[(PermissionScope::PullRequests, Access::Read)]);
    assert!(!shares(&job(&READ), &lint));
}

#[test]
fn a_host_with_a_job_level_gate_or_needs_is_not_shared() {
    let lint = job(&[(PermissionScope::Contents, Access::Read)]);
    let mut gated = job(&READ);
    gated.gate = Some(gate());
    assert!(!shares(&gated, &lint));
    let mut waiting = job(&READ);
    waiting.needs = vec![JobId::from_static("plan")];
    assert!(!shares(&waiting, &lint));
}

#[test]
fn a_job_with_its_own_gate_or_needs_is_not_shared() {
    let host = job(&READ);
    let mut gated = job(&[(PermissionScope::Contents, Access::Read)]);
    gated.gate = Some(gate());
    assert!(!shares(&host, &gated));
    let mut waiting = job(&[(PermissionScope::Contents, Access::Read)]);
    waiting.needs = vec![JobId::from_static("plan")];
    assert!(!shares(&host, &waiting));
}

#[test]
fn a_folded_job_adds_its_own_timeout_to_the_host_once() {
    let mut host = job(&READ);
    let mut folded = job(&[(PermissionScope::Contents, Access::Read)]);
    folded.timeout_minutes = 25;
    append(&mut host, &folded, std::iter::empty());
    assert_eq!(host.timeout_minutes, 55);
}

#[test]
fn a_job_whose_budget_would_take_the_host_past_the_job_limit_is_not_shared() {
    let mut host = job(&READ);
    host.timeout_minutes = 350;
    let mut fits = job(&[(PermissionScope::Contents, Access::Read)]);
    fits.timeout_minutes = 10;
    assert!(shares(&host, &fits));
    let mut over = fits.clone();
    over.timeout_minutes = 11;
    assert!(!shares(&host, &over));
}
