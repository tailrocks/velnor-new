// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{
    BuildRecord, CargoCommand, Job, JobId, LaneFeatures, RepoPath, RunnerLabel, Step, TestNeed,
};

use super::RootJobs;
use crate::base_cache::save_steps;
use crate::plan::setup_units;
use crate::plan_tools::sources_registry;

const LANE_JOB_PREFIX: &str = "rust-lane";

impl RootJobs<'_> {
    pub(super) fn saves(&self, job: &JobId, archive: Option<RepoPath>, sources: bool) -> Vec<Step> {
        let restored = sources_registry(self.facts, &self.facts.config.runner);
        let registry = restored.filter(|_| sources);
        save_steps(
            self.facts,
            self.unit,
            self.lane,
            job,
            archive,
            restored.is_some(),
            registry,
        )
    }

    fn lane_saves(&self, id: &JobId, runner: Option<&RunnerLabel>) -> Vec<Step> {
        let own = sources_registry(self.facts, runner.unwrap_or(&self.facts.config.runner));
        let primary = sources_registry(self.facts, &self.facts.config.runner);
        save_steps(
            self.facts,
            self.unit,
            self.lane,
            id,
            None,
            own.is_some(),
            own.filter(|own| Some(*own) != primary),
        )
    }

    pub(super) fn parallel_lanes(&self) -> Vec<Job> {
        if self.unit.grouped {
            return Vec::new();
        }
        let mut taken: Vec<JobId> = Vec::new();
        let mut jobs = Vec::new();
        for member in &self.members {
            for lane in member.parallel_lanes(self.facts) {
                let id = lane_id(&lane.features, &taken);
                taken.push(id.clone());
                let id = self.id(id);
                let timeout = lane.timeout_minutes;
                let quick = lane.commands.iter().any(CargoCommand::is_compile_check);
                let runner = lane.job.runner.as_ref().map(|runner| &runner.label);
                let gated =
                    if lane.packages.is_empty() || !crate::lane::pr_lane_packages(self.facts) {
                        Vec::new()
                    } else {
                        crate::lane::cover::gated_packages(&member.root, &lane)
                    };
                let mut steps = self.setup_on(&id, runner.unwrap_or(&self.facts.config.runner));
                let mut tests: Vec<Step> = self
                    .cargo(member, lane.commands)
                    .into_iter()
                    .map(|step| self.heavy(step))
                    .collect();
                if lane.job.needs.contains(&TestNeed::Docker) {
                    let gate = tests.first().and_then(|test| test.gate.clone());
                    tests.insert(0, Self::docker_check(gate));
                }
                steps.extend(self.member_steps(member, tests));
                steps.extend(self.audit());
                steps.extend(self.lane_saves(&id, runner));
                let mut job = self.lane_job(id, steps, false);
                if crate::lane::lane_job_fixes(self.facts) {
                    if quick {
                        job.pr = crate::plan::quick(self.facts);
                    }
                    job.build_record = BuildRecord::TestsAndLanes;
                }
                if !gated.is_empty() {
                    job.gate = self.lane.job_of_packages(&gated).or(job.gate);
                }
                if let Some(minutes) = timeout {
                    job.timeout_minutes = minutes;
                }
                if let Some(runner) = runner {
                    job.runs_on = runner.clone();
                    job.machine = lane.apart.then(|| runner.clone());
                }
                jobs.push(job);
            }
        }
        jobs
    }

    pub(super) fn setup_on(&self, job: &JobId, runner: &RunnerLabel) -> Vec<Step> {
        setup_units(
            self.facts,
            std::slice::from_ref(self.unit),
            self.lane,
            std::slice::from_ref(job),
            runner,
        )
    }
}

/// Flags are part of the id, so lanes differing only by a flag get distinct jobs and cache keys.
fn lane_words(features: &LaneFeatures) -> String {
    let mut words = Vec::new();
    if features.all {
        words.push("all-features".to_owned());
    }
    if features.no_default {
        words.push("no-default".to_owned());
    }
    words.extend(features.names.iter().cloned());
    words.join("-")
}

fn lane_id(features: &LaneFeatures, taken: &[JobId]) -> JobId {
    let mut slug = String::new();
    for c in lane_words(features).chars() {
        let c = if c.is_ascii_alphanumeric() {
            c.to_ascii_lowercase()
        } else {
            '-'
        };
        if c != '-' || !slug.ends_with('-') {
            slug.push(c);
        }
    }
    let base = format!("{LANE_JOB_PREFIX}-{}", slug.trim_matches('-'));
    let mut name = base.clone();
    let mut copy = 1;
    while taken.iter().any(|id| id.as_str() == name) {
        copy += 1;
        name = format!("{base}-{copy}");
    }
    JobId::new(name).unwrap_or_else(|_| JobId::from_static(LANE_JOB_PREFIX))
}
