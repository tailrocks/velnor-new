// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::thread;
use std::time::Duration;

use super::{api_url, http, required, variable};
use crate::error::CiError;
use crate::github::Repo;
use crate::merge_group::{commit, workflow_file};
use crate::verdict_carry::{Carrier, Carry, DEFAULT_MAX_POLLS, DEFAULT_POLL_SECONDS, delays};
use crate::verdict_target::CarryTarget;

const LOOKUP_TIMEOUT: Duration = Duration::from_secs(30);
const UNSETTLED_POLLS: u64 = 4;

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
    let github = http::HttpGitHub::new(api_url(), required("GITHUB_TOKEN")?, LOOKUP_TIMEOUT);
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
        if polls >= max_polls {
            return Err(waiting);
        }
        polls += 1;
        thread::sleep(Duration::from_secs(waits.next().unwrap_or(initial)));
    }
}
