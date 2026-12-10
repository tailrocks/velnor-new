// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt;

use velnor_model::CACHE_KEY_MAX_UNITS;

use crate::pinned_actions::{
    ACTIONS_CACHE, ATTEST_BUILD_PROVENANCE, DOCKER_BUILD_PUSH, DOCKER_LOGIN, DOCKER_SETUP_BUILDX,
    GITHUB_SCRIPT, MR_BOXINGTON,
};

mod check;
mod model;
mod secrets;

pub use check::check_rules;
pub(crate) use check::holds_app_token;
pub use model::{
    RenderedConcurrency, RenderedContainer, RenderedJob, RenderedMatrix, RenderedMatrixSource,
    RenderedReuse, RenderedStep, RenderedTrusted, RenderedWorkflow, Value,
};

pub const SETUP_VELNOR_ACTION: &str = "tailrocks/velnor-new/actions/setup-velnor";

pub const APP_TOKEN_ACTION: &str = "actions/create-github-app-token";

pub const ALLOWED_ACTIONS: &[&str] = &[
    "actions/checkout",
    APP_TOKEN_ACTION,
    "actions/cache/restore",
    "actions/cache/save",
    "actions/upload-artifact",
    "actions/download-artifact",
    MISE_ACTION,
    SETUP_VELNOR_ACTION,
    MBX_ACTION,
    ATTEST_BUILD_PROVENANCE.action,
    DOCKER_LOGIN.action,
    DOCKER_SETUP_BUILDX.action,
    DOCKER_BUILD_PUSH.action,
    GITHUB_SCRIPT.action,
    MR_BOXINGTON.action,
    ACTIONS_CACHE.action,
];

pub(crate) const MBX_ACTION: &str = "jdx/mr-boxington-action";
pub(crate) const MISE_ACTION: &str = "jdx/mise-action";

pub const MAX_RUN_CHARACTERS: usize = 2_000;
pub const MAX_WORKFLOW_BYTES: usize = 500_000;
pub const MAX_ENV_CHARACTERS: usize = 100_000;
pub(crate) use crate::expression_length::MAX_EXPRESSION_CHARACTERS;

const FORBIDDEN_WORDS: &[&str] = &["if", "for", "while", "case", "coproc"];
const FORBIDDEN_SYMBOLS: &[&str] = &["|", "&", "&&", "||", ";", "$(", "`", "<(", ">("];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rule {
    MultiLineRun,
    ForbiddenSyntax(&'static str),
    RunTooLong,
    ExpressionInRun,
    ShellKey,
    NotExactlyOneOfRunAndUses,
    ActionNotAllowed(String),
    ActionNotPinned(String),
    ActionPinMismatch {
        action: String,
        commit: &'static str,
    },
    LiteralCredential {
        action: String,
        input: String,
    },
    MiseActionInTokenJob,
    MiseReadsRepositoryConfig,
    MiseLoadsRepositoryConfigInBuildJob,
    UnreadableCommandInTokenJob,
    CombinedCacheNotLastStep,
    TokenJobRunnerNotX64(String),
    SecretJobMatrix,
    AppKeyJobWritesEnvironment,
    SelfHostedPoolNotX64(String),
    ReleaseAppKeyHelperTooOld(String),
    WorkflowTooLarge(usize),
    SourceRootsEnvCollision(String),
    CacheKeyTooLong(usize),
    OutputNameCollision(String),
    DistFileCollision(String),
    EnvTooLong(usize),
    ExpressionTooLong(usize),
    ConditionTooLong(usize),
    ImageBoundary(&'static str),
    ReusableStepNameShared(String),
    JobNameShared(String),
    BuildOnlyTwinUnparsable(String),
    PrivateSourcesCycle(Vec<String>),
    NeedsCycle(String),
    LintReadsDownloadWithoutAudit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleViolation {
    pub job: String,
    pub step: usize,
    pub rule: Rule,
}

impl fmt::Display for RuleViolation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(message) = crate::rule_messages::whole_workflow(&self.rule, &self.job) {
            return f.write_str(&message);
        }
        write!(f, "job {} step {}: ", self.job, self.step + 1)?;
        match &self.rule {
            Rule::PrivateSourcesCycle(jobs) => write!(
                f,
                "the private-sources job would wait on recipient jobs in its dependency chain: {}",
                jobs.join(" -> ")
            ),
            Rule::NeedsCycle(job) => write!(f, "the needs graph contains a cycle involving {job}"),
            Rule::LintReadsDownloadWithoutAudit => {
                f.write_str("a lint-reads download has no audit for its root")
            }
            Rule::MultiLineRun => f.write_str("a run value has more than one line"),
            Rule::ForbiddenSyntax(token) => write!(f, "a run value contains `{token}`"),
            Rule::RunTooLong => write!(
                f,
                "a run value is longer than {MAX_RUN_CHARACTERS} characters"
            ),
            Rule::ExpressionInRun => {
                f.write_str("a run value contains an expression; pass it through env")
            }
            Rule::NotExactlyOneOfRunAndUses => {
                f.write_str("a step needs exactly one of run and uses")
            }
            Rule::ShellKey => f.write_str("a step sets shell"),
            Rule::ActionNotAllowed(action) => {
                write!(f, "action {action} is not on the allowed list")
            }
            Rule::ActionNotPinned(action) => {
                write!(f, "action {action} is not pinned to a full commit SHA")
            }
            Rule::ActionPinMismatch { action, commit } => write!(
                f,
                "action {action} is accepted only at commit {commit}; use that commit"
            ),
            Rule::LiteralCredential { action, input } => write!(
                f,
                "action {action} input {input} is a literal; pass it through a secrets or env expression"
            ),
            Rule::MiseActionInTokenJob => f.write_str(
                "a job that holds the release App token uses jdx/mise-action, which reads the repository's mise config",
            ),
            Rule::MiseReadsRepositoryConfig => f.write_str(
                "a job that holds the release App token runs mise without --no-config --no-env --no-hooks",
            ),
            Rule::MiseLoadsRepositoryConfigInBuildJob => f.write_str(
                "a job that checks out the repository or holds the release App token runs mise without --no-config --no-env --no-hooks, sets up jdx/mise-action in a way that reads the repository's mise config, lacks MISE_NO_CONFIG, MISE_NO_ENV and MISE_NO_HOOKS set to 1 or MISE_AUTO_INSTALL set to 0 in its env, or overrides MISE_NO_CONFIG, MISE_NO_ENV or MISE_NO_HOOKS in a step other than the install step",
            ),
            Rule::UnreadableCommandInTokenJob => f.write_str(
                "a job that holds the release App token runs a command that cannot be read, which may run mise with the repository config",
            ),
            Rule::CombinedCacheNotLastStep => f.write_str(crate::combined_cache::MESSAGE),
            Rule::ReleaseAppKeyHelperTooOld(_)
            | Rule::WorkflowTooLarge(_)
            | Rule::SourceRootsEnvCollision(_)
            | Rule::OutputNameCollision(_)
            | Rule::DistFileCollision(_) => Ok(()),
            Rule::CacheKeyTooLong(length) => write!(
                f,
                "a cache key can be {length} UTF-16 code units long at run time, and actions/cache allows at most {CACHE_KEY_MAX_UNITS}; shorten the job id or the root directory name"
            ),
            Rule::EnvTooLong(length) => write!(
                f,
                "an env value can expand to {length} UTF-8 bytes, and the limit is {MAX_ENV_CHARACTERS}; the required gate's needs JSON includes every dependency's outputs, so reduce the Cargo roots or package outputs"
            ),
            Rule::ExpressionTooLong(length) => write!(
                f,
                "an env value joins its expressions into one of {length} characters, and GitHub fails a step whose expression is over {MAX_EXPRESSION_CHARACTERS}; shorten it or pass a list without per-entry expressions"
            ),
            Rule::ConditionTooLong(length) => write!(
                f,
                "an if condition is {length} characters, and GitHub fails a step whose expression is over {MAX_EXPRESSION_CHARACTERS}; narrow the gate or read the selection from fewer places"
            ),
            Rule::ImageBoundary(why) => f.write_str(why),
            Rule::ReusableStepNameShared(name) => write!(
                f,
                "the step {name:?} can be reused from a pull request run, which matches steps by name, and another step of the job has the same name; rename one of them"
            ),
            Rule::JobNameShared(name) => write!(
                f,
                "the job {name:?} shares its name with another job's name or id, and a pull request verdict matches a job by name; rename one of them"
            ),
            Rule::BuildOnlyTwinUnparsable(name) => write!(
                f,
                "the step {name:?} has a command the build-only twin cannot be derived from, because it holds a command substitution, ANSI-C quoting, a backtick or an unbalanced quote; simplify the filter"
            ),
            Rule::SelfHostedPoolNotX64(runner) => write!(
                f,
                "self_hosted_only moves this linux x64 job to {runner:?}, and nothing shows that pool is linux x64: rename the pool to name {}, or declare `os = \"linux\"` in rust-ci.toml (`runner` only; `credential_runner` has no `os` key, so rename it); `os` never lifts an arm or other-OS word",
                velnor_model::LINUX_X64_NAMING
            ),
            Rule::SecretJobMatrix => f.write_str(
                "a job that holds the App private key or a registry secret takes no matrix, because a leg can land on a runner that does not name linux x64; split it into one job per runner",
            ),
            Rule::AppKeyJobWritesEnvironment => f.write_str(
                "a step of a job that reads the App private key writes GITHUB_ENV or GITHUB_OUTPUT, which would relay the key to later steps; remove the write",
            ),
            Rule::TokenJobRunnerNotX64(runner) => write!(
                f,
                "runner {runner:?} is not a linux x64 runner, and the pinned mise digest is for linux x64 only; set rust-ci runner (for the private-sources job, [private_sources] runner) to ubuntu-26.04, or rename the pool to name {}; `os` never lifts this rule",
                velnor_model::LINUX_X64_NAMING
            ),
        }
    }
}
