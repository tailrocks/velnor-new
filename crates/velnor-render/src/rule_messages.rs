// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::rules::{MAX_ENV_CHARACTERS, MAX_EXPRESSION_CHARACTERS, MAX_WORKFLOW_BYTES, Rule};
use velnor_model::CACHE_KEY_MAX_UNITS;
use velnor_model::helper_gates::RELEASE_APP_HELPER_MINT;

#[path = "size_report.rs"]
pub(crate) mod size_report;

pub(crate) fn secret_job(rule: &Rule) -> Option<String> {
    match rule {
        Rule::SelfHostedPoolNotX64(runner) => Some(format!(
            "self_hosted_only moves this linux x64 job to {runner:?}, and nothing shows that pool is linux x64: rename the pool to name {}, or declare `os = \"linux\"` in rust-ci.toml (`runner` only; `credential_runner` has no `os` key, so rename it); `os` never lifts an arm or other-OS word",
            velnor_model::LINUX_X64_NAMING
        )),
        Rule::SecretJobMatrix => Some(
            "a job that holds the App private key or a registry secret takes no matrix, because a leg can land on a runner that does not name linux x64; split it into one job per runner".to_owned(),
        ),
        Rule::AppKeyJobWritesEnvironment => Some(
            "a step of a job that reads the App private key writes GITHUB_ENV or GITHUB_OUTPUT, which would relay the key to later steps; remove the write".to_owned(),
        ),
        Rule::TokenJobRunnerNotX64(runner) => Some(format!(
            "runner {runner:?} is not a linux x64 runner, and the pinned mise digest is for linux x64 only; set rust-ci runner (for the private-sources job, [private_sources] runner) to ubuntu-26.04, or rename the pool to name {}; `os` never lifts this rule",
            velnor_model::LINUX_X64_NAMING
        )),
        _ => None,
    }
}

pub(crate) fn step_detail(rule: &Rule) -> Option<String> {
    match rule {
        Rule::PrivateSourcesCycle(jobs) => Some(format!(
            "the private-sources job would wait on recipient jobs in its dependency chain: {}",
            jobs.join(" -> ")
        )),
        Rule::NeedsCycle(job) => Some(format!("the needs graph contains a cycle involving {job}")),
        Rule::LintReadsDownloadWithoutAudit => {
            Some("a lint-reads download has no audit for its root".to_owned())
        }
        Rule::DuplicateArtifactName(name) => Some(format!(
            "uploads artifact {name:?}, which another non-matrix upload step already uploads; give each upload-artifact step a distinct name"
        )),
        _ => None,
    }
}

pub(crate) fn v30(rule: &Rule) -> Option<String> {
    match rule {
        Rule::TimeoutOutOfRange(minutes) => Some(format!(
            "the job timeout is {minutes} minutes; a job needs an explicit timeout between 1 and 1440 minutes"
        )),
        Rule::SccacheWrapper { job_level } => Some(format!(
            "{} sets RUSTC_WRAPPER=sccache; mbx defers to an external wrapper and bypasses its cache, so sccache is forbidden",
            if *job_level { "the job env" } else { "the step" }
        )),
        Rule::PrettierFormatter => {
            Some("a step runs prettier; the formatter is oxfmt".to_owned())
        }
        Rule::MissingTsrsSoundness { key, expected } => Some(format!(
            "a job that runs oxlint/tsrs must set {key}={expected}"
        )),
        Rule::OxcThreadsExceedCap { value, cap } => Some(format!(
            "an oxlint/tsrs command requests {value} threads, above the configured cap of {cap}"
        )),
        Rule::GitleaksWithoutIgnoreAllow => Some(
            "a gitleaks step must scan the tree with --ignore-gitleaks-allow and must not rely on a diff-only scan".to_owned(),
        ),
        Rule::InvalidMbxLinker(selector) => Some(format!(
            "MBX_LINKER {selector:?} is not a valid mbx 2.7.1 linker; {}",
            velnor_model::RustCiConfig::LINKER_SYNTAX
        )),
        _ => None,
    }
}

pub(crate) fn size(rule: &Rule) -> Option<String> {
    match rule {
        Rule::CacheKeyTooLong(length) => Some(format!(
            "a cache key can be {length} UTF-16 code units long at run time, and actions/cache allows at most {CACHE_KEY_MAX_UNITS}; shorten the job id or the root directory name"
        )),
        Rule::EnvTooLong(length) => Some(format!(
            "an env value can expand to {length} UTF-8 bytes, and the limit is {MAX_ENV_CHARACTERS}; the required gate's needs JSON includes every dependency's outputs, so reduce the Cargo roots or package outputs"
        )),
        Rule::ExpressionTooLong(length) => Some(format!(
            "an env value joins its expressions into one of {length} characters, and GitHub fails a step whose expression is over {MAX_EXPRESSION_CHARACTERS}; shorten it or pass a list without per-entry expressions"
        )),
        Rule::ConditionTooLong(length) => Some(format!(
            "an if condition is {length} characters, and GitHub fails a step whose expression is over {MAX_EXPRESSION_CHARACTERS}; narrow the gate or read the selection from fewer places"
        )),
        _ => None,
    }
}

pub(crate) fn whole_workflow(rule: &Rule, job: &str) -> Option<String> {
    match rule {
        Rule::WorkflowTooLarge(bytes) => {
            let detail = if job.is_empty() {
                String::new()
            } else {
                format!(" ({job})")
            };
            Some(format!(
                "the workflow is {bytes} bytes, and GitHub does not start a workflow file above {MAX_WORKFLOW_BYTES} bytes{detail}; reduce the workflow size"
            ))
        }
        Rule::OutputNameCollision(name) => Some(format!(
            "the tag job would define the output {name} twice: it is both a released package and the commit output of another package; rename the package"
        )),
        Rule::SourceRootsEnvCollision(name) => Some(format!(
            "two different Cargo root lists would both be written to the workflow env entry {name}; the name is a hash of the list, so this is a hash collision and the generator will not let one list overwrite the other"
        )),
        Rule::DistFileCollision(name) => Some(format!(
            "job {job} downloads two artifacts that both contain {name} into the same dist folder, so one would overwrite the other; give the binaries distinct asset names"
        )),
        Rule::BuildToolsMissing => Some(
            "the plan builds binaries or installs mr-boxington, and no build tools were resolved for it; resolve them with ReleasePlan::build_tools and pass the result".to_owned(),
        ),
        Rule::ReleaseAppKeyHelperTooOld(version) => {
            let (major, minor, patch) = RELEASE_APP_HELPER_MINT.first();
            Some(format!(
                "a job holds the release App key, which only `velnor-ci app-token` may receive, and velnor-ci {version} lacks it; pin velnor-ci {major}.{minor}.{patch} or later with `velnor-gen pin-helper {major}.{minor}.{patch}`"
            ))
        }
        Rule::DuplicateJobId(id) => Some(format!(
            "the workflow defines more than one job with id {id:?}"
        )),
        _ => None,
    }
}
