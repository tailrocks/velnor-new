// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::ops::RangeInclusive;
use std::sync::Mutex;

use super::{Server, State, count, lock};

#[derive(Debug, Clone, Default)]
pub(super) struct FakeJob {
    name: String,
    status: String,
    conclusion: Option<String>,
    started: Option<String>,
    steps: Vec<String>,
    early_steps: Vec<String>,
    steps_after: usize,
    listed_from: usize,
    concluded_from: usize,
    starts_from: usize,
}

impl Server {
    pub(crate) fn set_job(
        &self,
        name: &str,
        status: &str,
        conclusion: Option<&str>,
        started: Option<&str>,
    ) {
        lock(&self.state).jobs.retain(|job| job.name != name);
        self.add_job(name, status, conclusion, started);
    }

    pub(crate) fn add_job(
        &self,
        name: &str,
        status: &str,
        conclusion: Option<&str>,
        started: Option<&str>,
    ) {
        lock(&self.state).jobs.push(FakeJob {
            name: name.to_owned(),
            status: status.to_owned(),
            conclusion: conclusion.map(str::to_owned),
            started: started.map(str::to_owned),
            steps: Vec::new(),
            early_steps: Vec::new(),
            steps_after: 0,
            listed_from: 0,
            concluded_from: 0,
            starts_from: 0,
        });
    }

    pub(crate) fn set_steps(&self, name: &str, steps: &[&str], visible_after_call: usize) {
        for job in lock(&self.state)
            .jobs
            .iter_mut()
            .filter(|job| job.name == name)
        {
            job.steps = steps.iter().map(|step| (*step).to_owned()).collect();
            job.steps_after = visible_after_call;
        }
    }

    pub(crate) fn set_early_steps(&self, name: &str, steps: &[&str]) {
        for job in lock(&self.state)
            .jobs
            .iter_mut()
            .filter(|job| job.name == name)
        {
            job.early_steps = steps.iter().map(|step| (*step).to_owned()).collect();
        }
    }

    pub(crate) fn fail_jobs_from_call(&self, call: usize) {
        self.fail_jobs_calls(call..=usize::MAX);
    }

    pub(crate) fn fail_jobs_calls(&self, calls: RangeInclusive<usize>) {
        lock(&self.state).jobs_fail = Some(calls);
    }

    pub(crate) fn list_job_from_call(&self, name: &str, call: usize) {
        for job in lock(&self.state)
            .jobs
            .iter_mut()
            .filter(|job| job.name == name)
        {
            job.listed_from = call;
        }
    }

    pub(crate) fn conclude_job_from_call(&self, name: &str, call: usize) {
        for job in lock(&self.state)
            .jobs
            .iter_mut()
            .filter(|job| job.name == name)
        {
            job.concluded_from = call;
        }
    }

    pub(crate) fn start_job_from_call(&self, name: &str, call: usize) {
        for job in lock(&self.state)
            .jobs
            .iter_mut()
            .filter(|job| job.name == name)
        {
            job.starts_from = call;
        }
    }

    pub(crate) fn finish_job(&self, name: &str, conclusion: &str) {
        for job in lock(&self.state)
            .jobs
            .iter_mut()
            .filter(|job| job.name == name)
        {
            "completed".clone_into(&mut job.status);
            job.conclusion = Some(conclusion.to_owned());
        }
    }

    pub(crate) fn attempt(&self) -> u32 {
        lock(&self.state).attempt
    }

    pub(crate) fn rerun(&self, names: &[&str], started: &str) {
        let mut state = lock(&self.state);
        state.attempt += 1;
        started.clone_into(&mut state.attempt_started);
        for job in state
            .jobs
            .iter_mut()
            .filter(|job| names.contains(&job.name.as_str()))
        {
            *job = FakeJob {
                name: job.name.clone(),
                status: "queued".to_owned(),
                ..FakeJob::default()
            };
        }
    }
}

pub(super) fn attempt_route(state: &Mutex<State>, rest: &str) -> (u16, Vec<u8>) {
    let (attempt, started) = {
        let state = lock(state);
        (state.attempt.to_string(), state.attempt_started.clone())
    };
    match rest.split_once('/') {
        Some((asked, "jobs")) if asked == attempt => {
            count(state, "jobs");
            jobs(state)
        }
        None if rest == attempt => {
            count(state, "attempt");
            (
                200,
                serde_json::json!({ "run_attempt": attempt, "run_started_at": started })
                    .to_string()
                    .into_bytes(),
            )
        }
        _ => (404, br#"{"message":"no such attempt"}"#.to_vec()),
    }
}

fn jobs(state: &Mutex<State>) -> (u16, Vec<u8>) {
    let mut state = lock(state);
    state.job_calls += 1;
    let calls = state.job_calls;
    if state
        .jobs_fail
        .as_ref()
        .is_some_and(|failing| failing.contains(&calls))
    {
        return (500, br#"{"message":"jobs are unavailable"}"#.to_vec());
    }
    let items: Vec<serde_json::Value> = state
        .jobs
        .iter()
        .filter(|job| calls >= job.listed_from)
        .map(|job| {
            let listed = if calls >= job.steps_after {
                &job.steps
            } else {
                &job.early_steps
            };
            let steps: Vec<serde_json::Value> = listed
                .iter()
                .map(|name| match name.strip_prefix("pending:") {
                    Some(pending) => serde_json::json!({
                        "name": pending, "status": "pending", "conclusion": null
                    }),
                    None => serde_json::json!({
                        "name": name, "status": "completed", "conclusion": "success"
                    }),
                })
                .collect();
            let started = calls >= job.starts_from;
            serde_json::json!({
                "name": job.name,
                "status": if started { job.status.as_str() } else { "queued" },
                "conclusion": job.conclusion.as_ref().filter(|_| calls >= job.concluded_from),
                "started_at": job.started.as_ref().filter(|_| started),
                "steps": steps,
            })
        })
        .collect();
    (
        200,
        serde_json::json!({ "total_count": items.len(), "jobs": items })
            .to_string()
            .into_bytes(),
    )
}
