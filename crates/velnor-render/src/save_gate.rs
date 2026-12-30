// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{CargoCommand, Gate, HelperCommand, Job, PrRun, Step, StepKind, When};

use crate::gate::Setup;
use crate::rules::RenderedStep;
use crate::rules::Value;
use crate::save_condition::{
    Audited, Built, Compiled, Modes, audit_passed, audit_runs, builds_finished,
};
use crate::tests::Tests;

const BUILD_ID: &str = "build";
const AUDIT_ID: &str = "audit";
const COMPILE_ID: &str = "compile";
const SAVEABLE_ID: &str = "saveable";

#[derive(Clone, Debug, Default)]
pub(crate) struct SaveGate {
    ids: Vec<Option<String>>,
    required: Vec<String>,
    audit_runs: Vec<Option<String>>,
    saveable: Option<Saveable>,
    modes: Modes,
}

#[derive(Clone, Debug)]
struct Saveable {
    at: usize,
    terms: Vec<String>,
    gate: Option<Gate>,
    setup: Setup,
}

fn is_save(step: &Step) -> bool {
    matches!(
        step.when,
        When::SaveBase
            | When::SaveBaseDecided
            | When::SaveSources
            | When::FetchSources
            | When::FetchSourcesVerifiedTools
    )
}

fn is_audit(step: &Step) -> bool {
    matches!(
        step.kind,
        StepKind::Helper(HelperCommand::InputsAudit)
            | StepKind::InputsAuditRoot(_)
            | StepKind::InputsAuditRootWithLintReads { .. }
    )
}

fn lint_reads_download(steps: &[Step], audit: usize) -> Option<usize> {
    let StepKind::InputsAuditRootWithLintReads { directory, .. } = &steps.get(audit)?.kind else {
        return None;
    };
    steps[..audit].iter().rposition(|candidate| {
        matches!(&candidate.kind, StepKind::DownloadInputsReads { directory: root, .. } if root == directory)
    })
}

fn is_build(step: &Step) -> bool {
    matches!(&step.kind, StepKind::Cargo(command) if command.is_target_build())
}

fn is_compile_check(step: &Step) -> bool {
    matches!(&step.kind, StepKind::Cargo(command) if command.is_compile_check())
}

fn is_test_run(job: &Job, step: &Step) -> bool {
    match &step.kind {
        StepKind::Cargo(CargoCommand::NextestRun { .. }) => true,
        StepKind::Cargo(CargoCommand::NextestFeatures { reports: true, .. }) => {
            job.build_record.lanes()
        }
        _ => false,
    }
}

struct Recorded {
    compiled: Vec<Compiled>,
    audits: Vec<Audited>,
    checks: Vec<String>,
    replanned: bool,
}

fn record_before_save(
    gate: &mut SaveGate,
    job: &Job,
    first: usize,
    legacy: bool,
    restores: bool,
    tests: &Tests,
    modes: &Modes,
) -> Recorded {
    let saved_here = job.steps[first].gate.as_ref();
    let (mut compiled, mut audits) = (Vec::<Compiled>::new(), Vec::new());
    let mut checks = Vec::<String>::new();
    let mut replanned = false;
    for (index, step) in job.steps.iter().enumerate().take(first) {
        let setup = Setup::of(restores, replanned);
        replanned |= step.kind == StepKind::Helper(HelperCommand::PlanFull);
        if !legacy && is_test_run(job, step) {
            let test = tests.id(step.reads.as_ref().map(|plan| &plan.slug));
            compiled.push(Compiled {
                built: Built::Recorded(test),
                gate: step.gate.clone(),
                setup,
            });
        } else if is_build(step) {
            let id = format!("{BUILD_ID}_{}", compiled.len() + 1);
            gate.ids[index] = Some(id.clone());
            compiled.push(Compiled {
                built: Built::Step(id),
                gate: step.gate.clone(),
                setup,
            });
        } else if is_compile_check(step) && (!legacy || !compiled.is_empty()) {
            let id = format!("{COMPILE_ID}_{}", checks.len() + 1);
            gate.ids[index] = Some(id.clone());
            checks.push(id);
        } else if is_audit(step) {
            let id = format!("{AUDIT_ID}_{}", audits.len() + 1);
            gate.ids[index] = Some(id.clone());
            if !compiled.is_empty() {
                let before = audit_runs(&compiled, saved_here, modes);
                let condition = format!("${{{{ {} }}}}", before.join(" && "));
                gate.audit_runs[index] = Some(condition.clone());
                if let Some(download) = lint_reads_download(&job.steps, index) {
                    gate.audit_runs[download] = Some(condition);
                }
            }
            audits.push(Audited {
                id,
                when: step.when,
                setup,
            });
        }
    }
    Recorded {
        compiled,
        audits,
        checks,
        replanned,
    }
}

impl SaveGate {
    pub(crate) fn of(job: &Job) -> Self {
        let mut gate = Self {
            ids: vec![None; job.steps.len()],
            audit_runs: vec![None; job.steps.len()],
            ..Self::default()
        };
        let Some(first) = job.steps.iter().position(is_save) else {
            return gate;
        };
        let saved_here = job.steps[first].gate.as_ref();
        let legacy = !job.build_record.tests()
            || job
                .steps
                .iter()
                .any(|step| matches!(&step.kind, StepKind::Cargo(CargoCommand::NextestBuild)));
        let tests = Tests::of(job);
        let restores = crate::base_steps::job_setup(job).0;
        let modes = Modes::of(
            job.steps
                .iter()
                .take(first)
                .filter(|step| is_build(step) || (!legacy && is_test_run(job, step)))
                .filter_map(|step| step.gate.as_ref())
                .filter(|gate| Some(*gate) != saved_here),
        );
        let recorded = record_before_save(&mut gate, job, first, legacy, restores, &tests, &modes);
        let mut terms = Vec::new();
        if recorded.compiled.is_empty() {
            let ids = std::mem::take(&mut gate.ids);
            gate.ids = ids
                .into_iter()
                .map(|id| id.filter(|id| recorded.checks.contains(id)))
                .collect();
            gate.audit_runs.fill(None);
            if !recorded.checks.is_empty() {
                terms.push("success()".to_owned());
            }
        } else {
            terms = builds_finished(&recorded.compiled, saved_here, &modes);
            gate.modes = modes;
            terms.extend(recorded.audits.iter().map(audit_passed));
        }
        if !terms.is_empty() {
            terms.extend(
                recorded
                    .checks
                    .iter()
                    .map(|id| format!("steps.{id}.outcome != 'failure'")),
            );
            let setup = Setup::of(restores, recorded.replanned);
            if recorded.checks.is_empty() || setup == Setup::Before {
                gate.required = terms;
            } else {
                gate.required = vec![format!("steps.{SAVEABLE_ID}.outcome == 'success'")];
                gate.saveable = Some(Saveable {
                    at: first,
                    terms,
                    gate: saved_here.cloned(),
                    setup,
                });
            }
        }
        gate
    }

    pub(crate) fn mode_env(&self) -> Vec<(String, Value)> {
        self.modes
            .env()
            .into_iter()
            .map(|(name, read)| (name, Value::Expr(read)))
            .collect()
    }

    pub(crate) fn id(&self, index: usize) -> Option<&str> {
        self.ids.get(index)?.as_deref()
    }

    pub(crate) fn saveable(&self, index: usize) -> Option<RenderedStep> {
        let saveable = self.saveable.as_ref().filter(|found| found.at == index)?;
        Some(RenderedStep {
            id: Some(SAVEABLE_ID.to_owned()),
            name: "Record that the build can be saved".to_owned(),
            condition: crate::gate::condition(
                When::SaveBase,
                saveable.gate.as_ref(),
                saveable.setup,
                PrRun::Always,
                &[],
                &saveable.terms,
            ),
            run: Some("echo 'the build can be saved'".to_owned()),
            ..RenderedStep::generated()
        })
    }

    pub(crate) fn required(&self) -> &[String] {
        &self.required
    }

    pub(crate) fn audit_runs(&self, index: usize) -> Option<&str> {
        self.audit_runs.get(index)?.as_deref()
    }
}

pub(crate) fn settled(saved_after: &[String]) -> Vec<String> {
    if saved_after.is_empty() {
        vec!["success()".to_owned()]
    } else {
        saved_after.to_vec()
    }
}

#[cfg(test)]
mod tests {
    use super::lint_reads_download;
    use velnor_model::{LaneFeatures, PrRun, RepoPath, SetupOrder, Step, StepKind, When};

    fn step(kind: StepKind) -> Step {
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

    #[test]
    fn interleaved_download_is_paired_with_audit_for_its_root() {
        let root_a = Some(RepoPath::from_static("crates/a"));
        let root_b = Some(RepoPath::from_static("crates/b"));
        let steps = vec![
            step(StepKind::DownloadInputsReads {
                lint_job: velnor_model::JobId::from_static("lint"),
                directory: root_a.clone(),
                file: RepoPath::from_static("lint-reads"),
            }),
            step(StepKind::DownloadInputsReads {
                lint_job: velnor_model::JobId::from_static("lint"),
                directory: root_b.clone(),
                file: RepoPath::from_static("lint-reads"),
            }),
            step(StepKind::InputsAuditRootWithLintReads {
                lint_job: velnor_model::JobId::from_static("lint"),
                directory: root_a,
                file: RepoPath::from_static("lint-reads"),
            }),
            step(StepKind::InputsAuditRootWithLintReads {
                lint_job: velnor_model::JobId::from_static("lint"),
                directory: root_b,
                file: RepoPath::from_static("lint-reads"),
            }),
        ];
        let first_audit_condition = "audit A";
        let second_audit_condition = "audit B";
        let mut download_conditions = vec![None; steps.len()];
        download_conditions[lint_reads_download(&steps, 2).expect("root A download")] =
            Some(first_audit_condition);
        download_conditions[lint_reads_download(&steps, 3).expect("root B download")] =
            Some(second_audit_condition);
        assert_eq!(download_conditions[0], Some(first_audit_condition));
        assert_eq!(download_conditions[1], Some(second_audit_condition));
    }
}
