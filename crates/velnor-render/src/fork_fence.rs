// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{REFUSED_FORK_RUNNER, RunnerLabel};

use crate::rules::RenderedJob;

/// True for every event except a pull request from a fork.
const SAME_REPOSITORY: &str = "(!startsWith(github.event_name, 'pull_request') || github.event.pull_request.head.repo.full_name == github.repository)";
const SAME_OR_PRIVATE_REPOSITORY: &str = "(!startsWith(github.event_name, 'pull_request') || github.event.pull_request.head.repo.full_name == github.repository || github.event.repository.visibility == 'private')";

pub(crate) fn fork_fence(fork_runner: Option<&str>) -> &'static str {
    if fork_runner == Some(REFUSED_FORK_RUNNER) {
        SAME_OR_PRIVATE_REPOSITORY
    } else {
        SAME_REPOSITORY
    }
}

pub(crate) fn replace_hosted_runner(jobs: &mut [RenderedJob], hosted: &str, runner: &RunnerLabel) {
    let signs_with_identity = |job: &RenderedJob| {
        job.permissions.iter().any(|(scope, level)| {
            level == "write" && (scope == "id-token" || scope == "attestations")
        })
    };
    for job in jobs {
        if job.runs_on == hosted && !signs_with_identity(job) {
            runner.as_str().clone_into(&mut job.runs_on);
        }
    }
}
