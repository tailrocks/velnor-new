// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::job_trust_boundary_exceptions::{Exception, Guard};

const QUALIFICATION_TOKEN: &str = "Listed in the doc's Remaining same-job gaps: a manual workflow_dispatch qualification job with read-only permissions runs the committed qualification scripts with the job token by design; no release or publish path; tied to the committed view";
const CANCEL_TOKEN: &str = "Listed in the doc's Remaining same-job gaps: a manual qualification step is a fixed curl that cancels its own run with the job's actions write token; it runs no repository code; tied to the committed view";
const OIDC_PROBE: &str = "Listed in the doc's Remaining same-job gaps: a manual qualification step is a shell `test -n` of an environment variable; no repository code runs and the job has no checkout; tied to the committed view";
const DRIFT_TOKEN: &str = "Listed in the doc's Remaining same-job gaps: a scheduled and manual default-branch check with contents read runs the committed scripts/tag-ruleset-drift.mjs with the admin-read token secret by design; tied to the committed view";

const fn listed(workflow: &'static str, job: &'static str, step: &'static str, guard: Guard, violation: &'static str, reason: &'static str, shape: &'static str) -> Exception {
    Exception { workflow, job, step, guard, violation, reason, shape }
}

pub(crate) const REPOSITORY_EXCEPTIONS: &[Exception] = &[
    listed("repository/qualification.yml", "cancel-service-check", "Check the cancelled runs", Guard::Qualification, "token", QUALIFICATION_TOKEN, "qualification-cancel-service-check-check-the-cancelled-runs.json"),
    listed("repository/qualification.yml", "cancel-service-hosted", "Cancel the run mid-step", Guard::Qualification, "token", CANCEL_TOKEN, "qualification-cancel-service-hosted-cancel-the-run-mid-step.json"),
    listed("repository/qualification.yml", "cancel-service-scale-set", "Cancel the run mid-step", Guard::Qualification, "token", CANCEL_TOKEN, "qualification-cancel-service-scale-set-cancel-the-run-mid-step.json"),
    listed("repository/qualification.yml", "oidc-hosted", "Require OIDC request URL", Guard::Qualification, "provenance", OIDC_PROBE, "qualification-oidc-hosted-require-oidc-request-url.json"),
    listed("repository/qualification.yml", "oidc-scale-set", "Require OIDC request URL", Guard::Qualification, "provenance", OIDC_PROBE, "qualification-oidc-scale-set-require-oidc-request-url.json"),
    listed("repository/qualification.yml", "stable-sources-linux-cold", "Install pinned qualification tools", Guard::Qualification, "token", QUALIFICATION_TOKEN, "qualification-stable-sources-linux-cold-install-pinned-qualification-tools.json"),
    listed("repository/qualification.yml", "stable-sources-linux-warm", "Fetch exact source artifact metadata", Guard::Qualification, "token", QUALIFICATION_TOKEN, "qualification-stable-sources-linux-warm-fetch-exact-source-artifact-metadata.json"),
    listed("repository/qualification.yml", "stable-sources-linux-warm", "Install pinned qualification tools", Guard::Qualification, "token", QUALIFICATION_TOKEN, "qualification-stable-sources-linux-warm-install-pinned-qualification-tools.json"),
    listed("repository/qualification.yml", "stable-sources-producer-linux", "Install pinned qualification tools", Guard::Qualification, "token", QUALIFICATION_TOKEN, "qualification-stable-sources-producer-linux-install-pinned-qualification-tools.json"),
    listed("repository/tag-ruleset-drift.yml", "tag-ruleset-drift", "Check tag immutability rulesets", Guard::Ruleset, "token", DRIFT_TOKEN, "tag-ruleset-drift-tag-ruleset-drift-check-tag-immutability-rulesets.json"),
];
