// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{CargoCommand, HelperCommand, Step, StepKind};

use super::RootJobs;
use crate::audit_job::{AuditLocation, audit_when, audits_before_saves, audits_per_root};
use crate::plan::step;

impl RootJobs<'_> {
    pub(super) fn audit_with_clippy(&self) -> Vec<Step> {
        let Some(audit) = self.audit() else {
            return Vec::new();
        };
        let mut steps = Vec::new();
        for member in &self.members {
            for mut inventory in self.cargo(member, [CargoCommand::Clippy { extra: vec![] }]) {
                inventory.when = audit.when;
                inventory.gate.clone_from(&audit.gate);
                inventory.kind = StepKind::InputsClippy;
                steps.push(inventory);
            }
        }
        steps.push(audit);
        steps
    }
    pub(super) fn audit(&self) -> Option<Step> {
        if self.audit == AuditLocation::Separate {
            return None;
        }
        let when = audit_when(self.facts)?;
        let kind = if audits_per_root(self.facts) {
            StepKind::InputsAuditRoot(
                self.unit
                    .roots
                    .first()
                    .and_then(|root| root.manifest.parent()),
            )
        } else {
            StepKind::Helper(HelperCommand::InputsAudit)
        };
        Some(Step {
            when,
            gate: self.lane.steps(),
            ..step(kind)
        })
    }

    pub(super) fn audit_after_saves(&self) -> bool {
        !audits_before_saves(self.facts)
    }
}
