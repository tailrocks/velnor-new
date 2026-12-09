// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{PRIVATE_SOURCES_JOB_NAME, REFUSED_FORK_RUNNER, SelfHostedPools};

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

/// Moves the jobs of the built-in hosted default to a self-hosted pool. A job that holds a
/// credential, in an environment or as `contents: write`, goes to the credential pool.
/// A job that signs an identity stays, and `private-sources` moves only by its own key.
pub(crate) fn replace_hosted_runner(
    jobs: &mut [RenderedJob],
    hosted: &str,
    pools: SelfHostedPools<'_>,
) {
    let writes = |job: &RenderedJob, wanted: &str| {
        job.permissions
            .iter()
            .any(|(scope, level)| scope == wanted && level == "write")
    };
    for job in jobs {
        if job.runs_on != hosted
            || writes(job, "id-token")
            || writes(job, "attestations")
            || job.id == PRIVATE_SOURCES_JOB_NAME
        {
            continue;
        }
        let pool = if job.environment.is_some() || writes(job, "contents") {
            pools.credentials
        } else {
            pools.builds
        };
        pool.as_str().clone_into(&mut job.runs_on);
    }
}
