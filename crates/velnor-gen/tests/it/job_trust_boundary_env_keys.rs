// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value;

// The env names the generator emits at each level, checked equal to the golden
// samples by `the_env_allowlists_equal_the_names_the_generator_emits`. A name
// outside the list can change what a generated command runs (git, the loader,
// bash and cargo read the environment before the command does), so a step that
// sees one counts as repository code. Never list a name to silence a violation.
pub(crate) const WORKFLOW_ENV: &[&str] = &[
    "MISE_AUTO_INSTALL",
    "RUSTUP_AUTO_INSTALL",
];

pub(crate) const JOB_ENV: &[&str] = &[
    "ACTIONS_CACHE_MODE",
    "CARGO_HOME",
    "CARGO_TARGET_DIR",
    "MBX_GC_AUTO",
    "MBX_SHARE_OUT_DIR",
    "MISE_AUTO_INSTALL",
    "MISE_CARGO_HOME",
    "MISE_EXEC_AUTO_INSTALL",
    "MISE_LOCKFILE",
    "MISE_NO_CONFIG",
    "MISE_NO_ENV",
    "MISE_NO_HOOKS",
    "MISE_RUSTUP_HOME",
    "RUSTUP_HOME",
    "VELNOR_MBX_REPORTS",
    "VELNOR_MODE_0",
    "VELNOR_MODE_1",
    "VELNOR_MODE_2",
];

pub(crate) const STEP_ENV: &[&str] = &[
    "ACTOR",
    "ARTIFACT_ID",
    "BASE_CACHE_KEY",
    "BRANCH",
    "CACHE_HIT",
    "CACHE_KEY",
    "CACHE_OK",
    "CACHE_PREFIX",
    "CACHE_SAVE_ELIGIBLE",
    "CACHE_SAVE_REASON",
    "CARGO_BUILD_RUSTC",
    "CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER",
    "CARGO_BUILD_RUSTC_WRAPPER",
    "CARGO_HOME",
    "CARGO_INCREMENTAL",
    "CARGO_LOG",
    "CARGO_NET_OFFLINE",
    "CARGO_TARGET_DIR",
    "CARGO_TERM_COLOR",
    "CHECKED_OUT",
    "COMMIT",
    "DEFAULT_BRANCH",
    "DIGEST",
    "DOCTESTS_KNOWN",
    "EVENT",
    "EXACT",
    "EXPECTED_SOURCE_IDENTITY",
    "FAMILY",
    "G3_CANARY",
    "GATE_SPEC",
    "GH_TOKEN",
    "GITHUB_REPOSITORY",
    "GITHUB_TOKEN",
    "GIT_TOKEN",
    "HIT",
    "IMAGE",
    "IMAGE_TAG",
    "MACOSX_DEPLOYMENT_TARGET",
    "MATCHED",
    "MBX_VERSION",
    "MISE_CEILING_PATHS",
    "MISE_GLOBAL_CONFIG_FILE",
    "MISE_NO_CONFIG",
    "MISE_SHA256",
    "MISE_SYSTEM_CONFIG_FILE",
    "MISE_TRUSTED_CONFIG_PATHS",
    "MISE_VERSION",
    "MODE",
    "NEEDS_JSON",
    "NODE_HIT",
    "OS",
    "OWNER",
    "PROFILE",
    "PROOF",
    "PR_NUMBER",
    "PULL_REQUEST",
    "PUSHED_TAG",
    "REF_NAME",
    "REPOSITORY",
    "RUN_ID",
    "RUSTC",
    "RUSTC_WORKSPACE_WRAPPER",
    "RUSTC_WRAPPER",
    "RUSTUP_TOOLCHAIN",
    "SDK_VERSION",
    "SOURCES_ADMITTED",
    "SOURCES_ATTEMPT",
    "SOURCES_DIGEST",
    "SOURCES_ID",
    "SOURCES_LOCKS",
    "SOURCES_NAME",
    "SOURCES_ROOT_LOCK",
    "SOURCES_RUNNER_LOCK",
    "SOURCES_TREE",
    "SOURCE_DATE_EPOCH",
    "STAGED",
    "SUFFIX",
    "SUMS",
    "TAG",
    "TAG_RULESET_ADMIN_READ_TOKEN",
    "TARGET",
    "TEST_FILTER",
    "VELNOR_ANCHOR_CACHE_KEY",
    "VELNOR_ANCHOR_HIT",
    "VELNOR_ANCHOR_MATCHED",
    "VELNOR_API_URL",
    "VELNOR_APP_CLIENT_ID",
    "VELNOR_APP_PRIVATE_KEY",
    "VELNOR_APP_TOKEN",
    "VELNOR_BASE_MAX_AGE_DAYS",
    "VELNOR_BUDGET_SELECTION",
    "VELNOR_CACHE_BUDGET_BYTES",
    "VELNOR_CACHE_MANIFESTS",
    "VELNOR_CACHE_TARGETS",
    "VELNOR_COMMIT",
    "VELNOR_DELTA_PACKAGES",
    "VELNOR_EVIDENCE_ARTIFACT_ID",
    "VELNOR_HEAD_SHA",
    "VELNOR_HELPER_INSTALL_LAUNCHER",
    "VELNOR_HELPER_INSTALL_TOOLS",
    "VELNOR_HELPER_LAUNCHER",
    "VELNOR_HELPER_SHA256",
    "VELNOR_HUB_TOKEN",
    "VELNOR_HUB_USERNAME",
    "VELNOR_IMAGE_MATCHES",
    "VELNOR_MERGE_GROUP_HEAD_REF",
    "VELNOR_MISE_CONFIG",
    "VELNOR_MISE_LOCK",
    "VELNOR_PRIVATE_TOKEN",
    "VELNOR_REPORT_CACHES",
    "VELNOR_REPORT_DEFAULT_BRANCH",
    "VELNOR_REPORT_JOB_NAME",
    "VELNOR_REPORT_MACHINE",
    "VELNOR_REPORT_NEEDS",
    "VELNOR_REPORT_STEPS",
    "VELNOR_REPOSITORY_PRIVATE",
    "VELNOR_REQUIRED_CHECK",
    "VELNOR_SERVER_URL",
    "VELNOR_SOURCES_RECIPIENTS",
    "VELNOR_SOURCES_RESTORED",
    "VELNOR_SOURCES_SIGNING_KEY",
    "VELNOR_TESTS_RUN",
    "VELNOR_TOOLS_ANCHOR",
    "VELNOR_TOOLS_CACHE_KEY",
    "VELNOR_TOOLS_KEY",
    "VELNOR_TOOLS_VERIFIED",
    "VERIFIED",
    "VERSION",
];

// Names the generator emits only with one value.
const PINNED: &[(&str, &str)] = &[
    ("RUSTC", "rustc"),
    ("CARGO_BUILD_RUSTC", "rustc"),
    ("RUSTC_WRAPPER", ""),
    ("RUSTC_WORKSPACE_WRAPPER", ""),
    ("CARGO_BUILD_RUSTC_WRAPPER", ""),
    ("CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER", ""),
];

fn level_is_generated(env: &Value, allowed: &[&str]) -> bool {
    match env {
        Value::Null => true,
        Value::Object(map) => map.iter().all(|(name, value)| {
            allowed.contains(&name.as_str())
                && PINNED
                    .iter()
                    .all(|(pinned, only)| name != pinned || value == only)
        }),
        _ => false,
    }
}

// True when `env` at the step, job and workflow level holds only generator names.
pub(crate) fn env_is_generated(step: &Value, job: &Value, workflow: &Value) -> bool {
    level_is_generated(&step["env"], STEP_ENV)
        && level_is_generated(&job["env"], JOB_ENV)
        && level_is_generated(&workflow["env"], WORKFLOW_ENV)
}

pub(crate) fn allowed_pairs() -> std::collections::BTreeSet<(String, String)> {
    std::collections::BTreeSet::new()
}
