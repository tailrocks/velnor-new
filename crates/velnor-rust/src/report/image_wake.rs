// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use crate::plan::{gate_job, quick, step};
use velnor_model::helper_gates::IMAGE_WAKE_HELPER;
use velnor_model::{Access, Job, JobId, PermissionScope, Permissions, RepoFacts, StepKind, When};

const TIMEOUT_MINUTES: u16 = 10;

pub(crate) fn job(facts: &RepoFacts) -> Option<Job> {
    let release = facts
        .helper
        .as_ref()
        .filter(|release| release.version().at_least(IMAGE_WAKE_HELPER))
        .filter(|_| !facts.config.images.is_empty())?;
    Some(Job {
        name: Some("Wake the image run".to_owned()),
        needs: vec![crate::required_job::VERDICT_JOB],
        when: When::DefaultBranchPushAfterNeeds,
        pr: quick(facts),
        permissions: Permissions(BTreeMap::from([(PermissionScope::Actions, Access::Write)])),
        timeout_minutes: TIMEOUT_MINUTES,
        steps: vec![
            step(StepKind::InstallHelper(release.clone())),
            step(StepKind::WakeImage),
        ],
        ..gate_job(facts, JobId::from_static("image-wake"))
    })
}
