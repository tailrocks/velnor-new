// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::helper_gates::SHARED_RUNS_HELPER;
use velnor_model::{Job, StepKind};

use crate::rules::RenderedStep;

const MIN_RUN_BYTES: usize = 100;

pub(crate) fn mark(job: &Job, steps: &mut [RenderedStep]) {
    let Some(release) = job.steps.iter().find_map(|step| match &step.kind {
        StepKind::InstallHelper(release) => Some(release),
        _ => None,
    }) else {
        return;
    };
    if !release.version().at_least(SHARED_RUNS_HELPER) {
        return;
    }
    for step in steps {
        step.share_run = step.run.as_ref().is_some_and(|run| {
            !run.contains('\n')
                && (run.len() >= MIN_RUN_BYTES
                    || run.ends_with("restored --target-dir \"$CARGO_TARGET_DIR\""))
        });
    }
}
