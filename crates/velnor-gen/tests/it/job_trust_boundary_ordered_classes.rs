// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value;

use crate::job_trust_boundary_helpers::is_docker_build_action;

pub(crate) const ORDERED_VIOLATION: &str = "follows repository code";

const HELPER: &str = ". \"$VELNOR_EXEC\" ";
const CODE_RUNNERS: &[&str] = &[
    ". \"$VELNOR_EXEC\" run -- ",
    ". \"$VELNOR_EXEC\" run --require-doctests=",
    "mise --no-config --no-env --no-hooks exec ",
    "cargo ",
];
const PLUMBING_USES: &[(&str, &str)] = &[
    ("actions/cache/save", "saves the cache the build filled; reads nothing back into the job"),
    ("actions/cache/restore", "restores a cache entry; the entry is checked by the helper that planned it"),
    ("actions/upload-artifact", "uploads files the job produced; a later job downloads and verifies them"),
    ("actions/download-artifact", "downloads an artifact a verified job produced"),
    ("tailrocks/velnor-new/actions/setup-velnor", "installs the pinned helper by digest"),
    ("jdx/mise-action", "installs the pinned toolchain from the committed lock"),
    ("jdx/mr-boxington-action", "installs the pinned toolchain from the committed lock"),
    ("actions/cache", "restores and saves a cache entry the helper that planned it checks"),
];
const PLUMBING_HELPERS: &[&str] = &[
    "report", "cache decide", "cache budget", "cache trim", "cache purge-private", "inputs save", "inputs restore",
    "inputs restore-all", "sources fetch", "delta stage", "delta apply", "delta prepare", "plan", "prepare", "restored",
    "tools-verify record", "tools-local save", "tools-local restore", "tools-local clear", "image stage", "artifacts stage", "fetch",
];
const FIXED_ECHOES: &[&str] = &[
    "echo \"key=$CACHE_KEY\" >> \"$GITHUB_OUTPUT\"",
    "echo \"hash=$SOURCES_LOCKS\" >> \"$GITHUB_OUTPUT\"",
    "echo 'target cache saved after test failure'",
    "echo 'the build can be saved'",
    "echo 'skipped: no selected packages'",
    "echo \"$IMAGE $DIGEST\" >> \"$GITHUB_STEP_SUMMARY\"",
];

fn pinned(uses: &str, name: &str) -> bool {
    uses.split_once('@').is_some_and(|(base, sha)| {
        base.eq_ignore_ascii_case(name) && sha.len() == 40 && sha.bytes().all(|byte| byte.is_ascii_hexdigit())
    })
}

pub(crate) fn recognised_repository_code(step: &Value) -> bool {
    let run = step["run"].as_str().unwrap_or_default();
    step["uses"].as_str().is_some_and(|uses| uses.starts_with("./"))
        || is_docker_build_action(step)
        || CODE_RUNNERS.iter().any(|runner| run.starts_with(runner))
}

fn helper_plumbing(run: &str) -> bool {
    run.strip_prefix(HELPER).is_some_and(|rest| {
        PLUMBING_HELPERS
            .iter()
            .any(|name| rest == *name || rest.strip_prefix(name).is_some_and(|tail| tail.starts_with(' ')))
    })
}

pub(crate) fn plumbing(step: &Value, runs_code: bool) -> bool {
    if runs_code {
        return false;
    }
    if let Some(uses) = step["uses"].as_str() {
        return PLUMBING_USES.iter().any(|(name, _)| pinned(uses, name));
    }
    let run = step["run"].as_str().unwrap_or_default();
    if run.starts_with(HELPER) {
        return helper_plumbing(run);
    }
    FIXED_ECHOES.contains(&run)
}

pub(crate) fn exempt_after_repository_code(step: &Value, runs_code: bool) -> bool {
    recognised_repository_code(step) || plumbing(step, runs_code)
}
