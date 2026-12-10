// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use velnor_model::{
    Access, HelperRelease, Job, MBX_GRANT_JOB, PermissionScope, Permissions, RUNNER_X64, RepoFacts,
    RunnerLabel, StepKind,
};

use crate::lane::PLAN_JOB;
use crate::plan::{job, step};

const GRANT_TIMEOUT_MINUTES: u16 = 5;

pub(crate) fn insert_job(facts: &RepoFacts, helper: &HelperRelease, jobs: &mut Vec<Job>) {
    let grant = Job {
        name: Some("Request the mbx cache ticket".to_owned()),
        runs_on: RunnerLabel::from_static(RUNNER_X64),
        permissions: Permissions(BTreeMap::from([(PermissionScope::IdToken, Access::Write)])),
        timeout_minutes: GRANT_TIMEOUT_MINUTES,
        steps: vec![
            step(StepKind::InstallHelper(helper.clone())),
            step(StepKind::MbxGrant),
        ],
        ..job(facts, MBX_GRANT_JOB)
    };
    let at = jobs
        .iter()
        .position(|job| job.id == PLAN_JOB)
        .map_or(0, |plan| plan + 1);
    jobs.insert(at, grant);
}
