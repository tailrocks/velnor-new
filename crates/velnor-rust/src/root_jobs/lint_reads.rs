// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::helper_gates::LINT_READS_HELPER;
use velnor_model::{RepoPath, Step, StepKind, When};

use super::RootJobs;
use crate::audit_job::{AuditLocation, audit_when, audits_per_root};
use crate::plan::{LINT_JOB, step};

const LINT_READS_FILE: RepoPath = RepoPath::from_static("velnor-lint-reads.json");

impl RootJobs<'_> {
    pub(super) fn lint_reads_export(&self) -> Vec<Step> {
        if !self.lint_reads_enabled()
            || !audits_per_root(self.facts)
            || self.audit != AuditLocation::Inline
            || !self.has_tests()
        {
            return Vec::new();
        }
        let Some(when) = audit_when(self.facts).map(on_every_push) else {
            return Vec::new();
        };
        let directory = self
            .unit
            .roots
            .first()
            .and_then(|root| root.manifest.parent());
        let name = self.artifact_name();
        vec![
            Step {
                when,
                gate: self.lane.steps(),
                ..step(StepKind::InputsReadsExport {
                    root: directory,
                    output: LINT_READS_FILE,
                })
            },
            Step {
                when,
                gate: self.lane.steps(),
                ..step(StepKind::UploadInputsReads {
                    name,
                    file: LINT_READS_FILE,
                })
            },
        ]
    }

    pub(super) fn audit_with_lint_reads(&self) -> Vec<Step> {
        let Some(mut audit) = self.audit() else {
            return Vec::new();
        };
        if !self.lint_reads_enabled() || !audits_per_root(self.facts) || !self.has_tests() {
            return vec![audit];
        }
        let directory = self
            .unit
            .roots
            .first()
            .and_then(|root| root.manifest.parent());
        let download = Step {
            kind: StepKind::DownloadInputsReads {
                lint_job: self.id(LINT_JOB),
                directory: directory.clone(),
                file: RepoPath::from_static("velnor-lint-reads"),
            },
            ..audit.clone()
        };
        audit.kind = StepKind::InputsAuditRootWithLintReads {
            lint_job: self.id(LINT_JOB),
            directory,
            file: RepoPath::from_static("velnor-lint-reads"),
        };
        vec![download, audit]
    }

    pub(super) fn lint_reads_enabled(&self) -> bool {
        self.facts
            .helper
            .as_ref()
            .is_some_and(|helper| helper.version().at_least(LINT_READS_HELPER))
    }

    fn has_tests(&self) -> bool {
        self.members
            .iter()
            .any(|member| !member.tests(self.facts).is_empty())
    }

    fn artifact_name(&self) -> String {
        format!("{}-a${{{{ github.run_attempt }}}}", self.artifact_prefix())
    }

    fn artifact_prefix(&self) -> String {
        format!("velnor-input-reads-{}", self.unit.slug)
    }
}

const fn on_every_push(audit: When) -> When {
    match audit {
        When::FullAuditOrPullRequest => When::FullAuditOrPushOrPullRequest,
        other => other,
    }
}
