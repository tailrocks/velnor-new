// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::fmt;

use crate::ids::{JobId, PackageName, RootSlug};

pub const DRAFT_GUARD_STEP: &str =
    "Fail: CI is not requested on a draft pull request, so its jobs were skipped";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JobCondition {
    Lane(RootSlug),
    Group(RootSlug, JobId),
    Policy,
    Lint(RootSlug),
    PullRequestPackages(RootSlug, Vec<PackageName>),
    Schedule,
    ScheduleOrPush,
    ScheduleOrDispatch,
    ScheduleOrPushOrDispatch,
    DefaultBranchPush,
    MergeGroupNotPassed,
    NeededBy(Vec<JobId>),
}

impl JobCondition {
    pub fn parse(text: &str) -> Result<Self, String> {
        match text {
            "policy" => Ok(Self::Policy),
            "not-merge-group-passed" => Ok(Self::MergeGroupNotPassed),
            "schedule" => Ok(Self::Schedule),
            "schedule-or-dispatch" => Ok(Self::ScheduleOrDispatch),
            "schedule-or-push-or-dispatch" => Ok(Self::ScheduleOrPushOrDispatch),
            "schedule-or-push" => Ok(Self::ScheduleOrPush),
            "default-branch-push" => Ok(Self::DefaultBranchPush),
            other => other
                .strip_prefix("lane:")
                .and_then(|slug| RootSlug::new(slug).ok())
                .map(Self::Lane)
                .or_else(|| {
                    RootSlug::new(other.strip_prefix("lint:")?)
                        .ok()
                        .map(Self::Lint)
                })
                .or_else(|| {
                    let (slug, names) = other.strip_prefix("packages:")?.split_once(':')?;
                    let packages = names
                        .split(',')
                        .map(PackageName::new)
                        .collect::<Result<Vec<_>, _>>()
                        .ok()?;
                    Some(Self::PullRequestPackages(
                        RootSlug::new(slug).ok()?,
                        packages,
                    ))
                })
                .or_else(|| {
                    other
                        .strip_prefix("needed-by:")?
                        .split(',')
                        .map(JobId::new)
                        .collect::<Result<Vec<_>, _>>()
                        .ok()
                        .map(Self::NeededBy)
                })
                .or_else(|| {
                    let (slug, name) = other.strip_prefix("group:")?.split_once(':')?;
                    Some(Self::Group(
                        RootSlug::new(slug).ok()?,
                        JobId::new(name).ok()?,
                    ))
                })
                .ok_or_else(|| format!("`{other}` is not a job condition")),
        }
    }
}

impl fmt::Display for JobCondition {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Lane(slug) => write!(f, "lane:{slug}"),
            Self::Group(slug, name) => write!(f, "group:{slug}:{name}"),
            Self::PullRequestPackages(slug, packages) => {
                let names: Vec<&str> = packages.iter().map(PackageName::as_str).collect();
                write!(f, "packages:{slug}:{}", names.join(","))
            }
            Self::Policy => f.write_str("policy"),
            Self::Lint(slug) => write!(f, "lint:{slug}"),
            Self::Schedule => f.write_str("schedule"),
            Self::ScheduleOrDispatch => f.write_str("schedule-or-dispatch"),
            Self::ScheduleOrPushOrDispatch => f.write_str("schedule-or-push-or-dispatch"),
            Self::ScheduleOrPush => f.write_str("schedule-or-push"),
            Self::DefaultBranchPush => f.write_str("default-branch-push"),
            Self::MergeGroupNotPassed => f.write_str("not-merge-group-passed"),
            Self::NeededBy(consumers) => {
                let ids: Vec<&str> = consumers.iter().map(JobId::as_str).collect();
                write!(f, "needed-by:{}", ids.join(","))
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerdictJob {
    pub id: JobId,
    pub when: Vec<JobCondition>,
    pub tests: Vec<RootSlug>,
    pub reusable: bool,
    pub reusable_tests: BTreeMap<RootSlug, Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerdictSpec {
    pub plan: JobId,
    pub jobs: Vec<VerdictJob>,
}

impl VerdictJob {
    #[must_use]
    pub fn new(id: JobId, when: Vec<JobCondition>, tests: Vec<RootSlug>) -> Self {
        Self {
            id,
            when,
            tests,
            reusable: false,
            reusable_tests: BTreeMap::new(),
        }
    }
}

const ALWAYS: &str = "always";
const JOIN: char = '+';

impl VerdictSpec {
    pub fn parse(plan: &str, jobs: &[String], tests: &[String]) -> Result<Self, String> {
        let plan = JobId::new(plan).map_err(|e| e.to_string())?;
        let mut tests = pairs(tests, "--tests")?;
        let mut parsed: Vec<VerdictJob> = Vec::new();
        for (id, text) in pairs(jobs, "--job")? {
            let when = if text == ALWAYS {
                Vec::new()
            } else {
                text.split(JOIN)
                    .map(JobCondition::parse)
                    .collect::<Result<_, _>>()?
            };
            let slugs = tests
                .remove(&id)
                .map(|roots| {
                    roots
                        .split(',')
                        .map(RootSlug::new)
                        .collect::<Result<Vec<_>, _>>()
                        .map_err(|e| e.to_string())
                })
                .transpose()?
                .unwrap_or_default();
            parsed.push(VerdictJob::new(id, when, slugs));
        }
        if let Some(id) = tests.keys().next() {
            return Err(format!("--tests names {id}, which no --job names"));
        }
        Ok(Self { plan, jobs: parsed })
    }

    fn reuse(mut self, jobs: &[String], tests: &[String]) -> Result<Self, String> {
        for name in jobs {
            let job = self.job_mut(name, "--reuse")?;
            job.reusable = true;
        }
        for (name, lanes) in pairs(tests, "--reuse-tests")? {
            let job = self.job_mut(name.as_str(), "--reuse-tests")?;
            for lane in lanes.split(';') {
                let (slug, ids) = lane
                    .split_once(':')
                    .ok_or_else(|| format!("--reuse-tests expects ROOT:ID,ID, not `{lane}`"))?;
                let slug = RootSlug::new(slug).map_err(|e| e.to_string())?;
                let ids = ids.split(',').map(str::to_owned).collect();
                job.reusable_tests.insert(slug, ids);
            }
        }
        Ok(self)
    }

    fn job_mut(&mut self, name: &str, flag: &str) -> Result<&mut VerdictJob, String> {
        self.jobs
            .iter_mut()
            .find(|job| job.id.as_str() == name)
            .ok_or_else(|| format!("{flag} names {name}, which no --job names"))
    }

    pub fn from_text(text: &str) -> Result<Self, String> {
        let mut plan = None;
        let mut jobs = Vec::new();
        let mut tests = Vec::new();
        let mut reuse = Vec::new();
        let mut reuse_tests = Vec::new();
        let mut words = text.split_whitespace();
        while let Some(flag) = words.next() {
            let value = words
                .next()
                .ok_or_else(|| format!("the gate spec ends after {flag}"))?;
            match flag {
                "--plan" if plan.is_none() => plan = Some(value.to_owned()),
                "--plan" => return Err("the gate spec names --plan twice".to_owned()),
                "--job" => jobs.push(value.to_owned()),
                "--tests" => tests.push(value.to_owned()),
                "--reuse" => reuse.push(value.to_owned()),
                "--reuse-tests" => reuse_tests.push(value.to_owned()),
                other => return Err(format!("the gate spec holds `{other}`")),
            }
        }
        let plan = plan.ok_or("the gate spec has no --plan")?;
        Self::parse(&plan, &jobs, &tests)?.reuse(&reuse, &reuse_tests)
    }

    #[must_use]
    pub fn text(&self) -> String {
        let mut parts = vec![format!("--plan {}", self.plan)];
        for job in &self.jobs {
            let when = if job.when.is_empty() {
                ALWAYS.to_owned()
            } else {
                job.when
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(&JOIN.to_string())
            };
            parts.push(format!("--job {}={when}", job.id));
        }
        parts.extend(
            self.jobs
                .iter()
                .filter(|job| job.reusable)
                .map(|job| format!("--reuse {}", job.id)),
        );
        for job in self
            .jobs
            .iter()
            .filter(|job| !job.reusable_tests.is_empty())
        {
            let lanes = job
                .reusable_tests
                .iter()
                .map(|(slug, ids)| format!("{slug}:{}", ids.join(",")))
                .collect::<Vec<_>>()
                .join(";");
            parts.push(format!("--reuse-tests {}={lanes}", job.id));
        }
        for job in &self.jobs {
            if !job.tests.is_empty() {
                let slugs = job
                    .tests
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(",");
                parts.push(format!("--tests {}={slugs}", job.id));
            }
        }
        parts.join(" ")
    }
}

fn pairs(items: &[String], flag: &str) -> Result<BTreeMap<JobId, String>, String> {
    let mut map = BTreeMap::new();
    for item in items {
        let (id, value) = item
            .split_once('=')
            .ok_or_else(|| format!("{flag} expects ID=VALUE, not `{item}`"))?;
        let id = JobId::new(id).map_err(|e| e.to_string())?;
        if map.insert(id.clone(), value.to_owned()).is_some() {
            return Err(format!("{flag} names {id} twice"));
        }
    }
    Ok(map)
}
