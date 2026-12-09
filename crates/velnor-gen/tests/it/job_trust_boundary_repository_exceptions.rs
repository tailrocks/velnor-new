// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::job_trust_boundary_exceptions::{Exception, Guard};

const TOOLS_SAVE: &str = "Accepted tools save verdict: https://github.com/tailrocks/velnor-new/issues/3591#issuecomment-7532916737";
const QUALIFICATION_TOKEN: &str = "Listed in the doc's Remaining same-job gaps: a manual workflow_dispatch qualification job with read-only permissions runs the committed qualification scripts with the job token by design; no release or publish path; tied to the committed view";
const CANCEL_TOKEN: &str = "Listed in the doc's Remaining same-job gaps: a manual qualification step is a fixed curl that cancels its own run with the job's actions write token; it runs no repository code; tied to the committed view";
const OIDC_PROBE: &str = "Listed in the doc's Remaining same-job gaps: a manual qualification step is a shell `test -n` of an environment variable; no repository code runs and the job has no checkout; tied to the committed view";
const DRIFT_TOKEN: &str = "Listed in the doc's Remaining same-job gaps: a scheduled and manual default-branch check with contents read runs the committed scripts/tag-ruleset-drift.mjs with the admin-read token secret by design; tied to the committed view";

const fn tools_save(job: &'static str) -> Exception {
    Exception { workflow: "repository/ci.yml", job, step: "Record the tools save", guard: Guard::ToolsSave, violation: "verdict", reason: TOOLS_SAVE }
}

const fn listed(workflow: &'static str, job: &'static str, step: &'static str, violation: &'static str, reason: &'static str) -> Exception {
    Exception { workflow, job, step, guard: Guard::Listed, violation, reason }
}

pub(crate) const REPOSITORY_EXCEPTIONS: &[Exception] = &[
    tools_save("rust"),
    tools_save("rust-lane-local-mode"),
    tools_save("policy"),
    tools_save("lint-generated-check"),
    listed("repository/qualification.yml", "cancel-service-check", "Check the cancelled runs", "token", QUALIFICATION_TOKEN),
    listed("repository/qualification.yml", "cancel-service-hosted", "Cancel the run mid-step", "token", CANCEL_TOKEN),
    listed("repository/qualification.yml", "cancel-service-scale-set", "Cancel the run mid-step", "token", CANCEL_TOKEN),
    listed("repository/qualification.yml", "oidc-hosted", "Require OIDC request URL", "provenance", OIDC_PROBE),
    listed("repository/qualification.yml", "oidc-scale-set", "Require OIDC request URL", "provenance", OIDC_PROBE),
    listed("repository/qualification.yml", "stable-sources-linux-cold", "Install pinned qualification tools", "token", QUALIFICATION_TOKEN),
    listed("repository/qualification.yml", "stable-sources-linux-warm", "Fetch exact source artifact metadata", "token", QUALIFICATION_TOKEN),
    listed("repository/qualification.yml", "stable-sources-linux-warm", "Install pinned qualification tools", "token", QUALIFICATION_TOKEN),
    listed("repository/qualification.yml", "stable-sources-producer-linux", "Install pinned qualification tools", "token", QUALIFICATION_TOKEN),
    listed("repository/tag-ruleset-drift.yml", "tag-ruleset-drift", "Check tag immutability rulesets", "token", DRIFT_TOKEN),
];
