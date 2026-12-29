// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::cell::Cell;
use std::thread;
use std::time::{Duration, Instant};

use super::{api_url, http, required, variable};
use crate::error::CiError;
use crate::github::{GitHub, Repo};
use crate::merge_group::{commit, workflow_file};
use crate::verdict_carry::{
    Carrier, Carry, DEFAULT_MAX_POLLS, DEFAULT_MAX_SECONDS, DEFAULT_POLL_SECONDS, MAX_REQUESTS,
    delays,
};
use crate::verdict_target::CarryTarget;

const LOOKUP_TIMEOUT: Duration = Duration::from_secs(30);
const UNSETTLED_POLLS: u64 = 4;

struct Bounded {
    github: http::HttpGitHub,
    started: Instant,
    limit: Duration,
    requests_left: Cell<u32>,
}

impl Bounded {
    fn time_left(&self) -> Duration {
        self.limit.saturating_sub(self.started.elapsed())
    }

    fn out_of_time(&self) -> CiError {
        CiError::transient(format!(
            "the runs of this commit could not be read within {} seconds, so no verdict is carried; run again when the real run has ended",
            self.limit.as_secs()
        ))
    }
}

impl GitHub for Bounded {
    fn get(&self, path: &str) -> Result<String, CiError> {
        let time_left = self.time_left();
        if time_left.is_zero() {
            return Err(self.out_of_time());
        }
        let Some(left) = self.requests_left.get().checked_sub(1) else {
            return Err(CiError::new(format!(
                "the runs of this commit need more than the {MAX_REQUESTS} requests that one lookup may send, so no verdict is carried; push a new commit"
            )));
        };
        self.requests_left.set(left);
        self.github
            .get_within(path, LOOKUP_TIMEOUT.min(time_left))
            .map_err(|error| {
                if error.is_transient() && self.time_left().is_zero() {
                    self.out_of_time().context(&error.to_string())
                } else {
                    error
                }
            })
    }
}

fn number(name: &str, default: u64) -> Result<u64, CiError> {
    match variable(name).as_str() {
        "" => Ok(default),
        text => text
            .parse()
            .map_err(|e| CiError::new(format!("{name} is not a number: {e}"))),
    }
}

fn head_sha() -> Result<String, CiError> {
    let sha = required("VELNOR_HEAD_SHA")?;
    if commit(&sha) {
        Ok(sha.to_ascii_lowercase())
    } else {
        Err(CiError::new("VELNOR_HEAD_SHA is not a commit sha"))
    }
}

fn target(head: &str) -> Result<CarryTarget, CiError> {
    let path = required("GITHUB_EVENT_PATH")?;
    let payload = std::fs::read(&path)
        .map_err(|error| CiError::new(format!("cannot read GITHUB_EVENT_PATH {path}: {error}")))?;
    CarryTarget::from_event(&payload, head)
}

pub(super) fn run() -> Result<String, CiError> {
    let started = Instant::now();
    let repository = required("GITHUB_REPOSITORY")?;
    let repo = Repo::parse(&repository)?;
    let workflow_ref = required("GITHUB_WORKFLOW_REF")?;
    let file = workflow_file(&repository, &workflow_ref)
        .ok_or_else(|| {
            CiError::new("GITHUB_WORKFLOW_REF does not name a workflow of this repository")
        })?
        .to_owned();
    let check = required("VELNOR_REQUIRED_CHECK")?;
    let own: u64 = required("GITHUB_RUN_ID")?
        .parse()
        .map_err(|e| CiError::new(format!("GITHUB_RUN_ID is not a number: {e}")))?;
    let head = head_sha()?;
    let target = target(&head)?;
    let initial = number("VELNOR_CARRY_POLL_SECONDS", DEFAULT_POLL_SECONDS)?;
    let max_polls = number("VELNOR_CARRY_MAX_POLLS", DEFAULT_MAX_POLLS)?;
    let max_seconds = number("VELNOR_CARRY_MAX_SECONDS", DEFAULT_MAX_SECONDS)?;
    let github = Bounded {
        github: http::HttpGitHub::new(api_url(), required("GITHUB_TOKEN")?, LOOKUP_TIMEOUT),
        started,
        limit: Duration::from_secs(max_seconds),
        requests_left: Cell::new(MAX_REQUESTS),
    };
    let mut carrier = Carrier::new(&github, repo, file, head, target, check.clone(), own);
    let mut waits = delays(initial);
    let mut polls = 0;
    let mut unsettled = 0;
    loop {
        let waiting = match carrier.step() {
            Ok(Carry::Success(note)) => return Ok(note),
            Ok(Carry::Running(url)) => {
                unsettled = 0;
                CiError::new(format!(
                    "a {check} run of this commit ({url}) was still running after {polls} polls, so no verdict is carried; run again when the real run has ended"
                ))
            }
            Ok(Carry::Unsettled(reason)) => {
                if unsettled >= UNSETTLED_POLLS {
                    return Err(reason);
                }
                unsettled += 1;
                reason
            }
            Err(error) if error.is_transient() => error,
            Err(error) => return Err(error),
        };
        let wait = Duration::from_secs(waits.next().unwrap_or(initial));
        if polls >= max_polls || wait >= github.time_left() {
            return Err(waiting);
        }
        polls += 1;
        thread::sleep(wait);
    }
}
