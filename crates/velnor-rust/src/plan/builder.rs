// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{LaneFeatures, PrRun, SetupOrder, Step, StepKind, When};

pub(crate) fn step(kind: StepKind) -> Step {
    Step {
        kind,
        directory: None,
        manifest: None,
        features: LaneFeatures::default(),
        target_dir: None,
        when: When::Success,
        skip_after_merge_group: None,
        reuse: None,
        skip_when_cold: false,
        private_repo: false,
        pr: PrRun::Always,
        gate: None,
        any_gate: Vec::new(),
        reads: None,
        hosted_only: false,
        setup_order: SetupOrder::Unordered,
        timeout_minutes: None,
    }
}
