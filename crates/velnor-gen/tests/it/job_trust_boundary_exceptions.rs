// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::fs;

use serde_json::Value;

use crate::job_trust_boundary_exception_shape::the_shape_matches;
use crate::job_trust_boundary_exception_guards::{
    build_assets_guard, qualification_guard, ruleset_operation_guard,
};
use crate::job_trust_boundary_helpers::{
    PROVENANCE_VIOLATION, holds_provenance_write, needs_a_clean_job, secret_violation,
    token_reference, value_references_secret,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Check {
    Token,
    Secret,
}

#[derive(Clone, Copy)]
pub(crate) enum Guard {
    Qualification,
    BuildAssets,
    Ruleset,
    ImagePublish,
}

pub(crate) struct Exception {
    pub(crate) workflow: &'static str,
    pub(crate) job: &'static str,
    pub(crate) step: &'static str,
    pub(crate) guard: Guard,
    pub(crate) violation: &'static str,
    pub(crate) reason: &'static str,
    pub(crate) shape: &'static str,
}

macro_rules! entry {
    ($workflow:literal, $job:literal, $step:literal, $guard:ident, $violation:literal, $reason:literal, $shape:literal) => {
        Exception {
            workflow: $workflow,
            job: $job,
            step: $step,
            guard: Guard::$guard,
            violation: $violation,
            reason: $reason,
            shape: $shape,
        }
    };
}

const EXCEPTIONS: &[Exception] = &[
    entry!(
        "qualification/qualification.yml",
        "oidc-hosted",
        "Require OIDC request URL",
        Qualification,
        "provenance",
        "Accepted qualification: https://github.com/tailrocks/velnor-new/issues/3591#issuecomment-7533094612",
        "qualification-oidc-hosted-require-oidc-request-url.json"
    ),
    entry!(
        "qualification/qualification.yml",
        "oidc-scale-set",
        "Require OIDC request URL",
        Qualification,
        "provenance",
        "Accepted qualification: https://github.com/tailrocks/velnor-new/issues/3591#issuecomment-7533094612",
        "qualification-oidc-scale-set-require-oidc-request-url.json"
    ),
    entry!(
        "qualification/qualification.yml",
        "cancel-service-check",
        "Check the cancelled runs",
        Qualification,
        "token",
        "Accepted qualification: https://github.com/tailrocks/velnor-new/issues/3591#issuecomment-7533094612",
        "qualification-cancel-service-check-check-the-cancelled-runs.json"
    ),
    entry!(
        "qualification/qualification.yml",
        "cancel-service-hosted",
        "Cancel the run mid-step",
        Qualification,
        "token",
        "Accepted qualification: https://github.com/tailrocks/velnor-new/issues/3591#issuecomment-7533094612",
        "qualification-cancel-service-hosted-cancel-the-run-mid-step.json"
    ),
    entry!(
        "qualification/qualification.yml",
        "cancel-service-scale-set",
        "Cancel the run mid-step",
        Qualification,
        "token",
        "Accepted qualification: https://github.com/tailrocks/velnor-new/issues/3591#issuecomment-7533094612",
        "qualification-cancel-service-scale-set-cancel-the-run-mid-step.json"
    ),
    entry!(
        "qualification/qualification.yml",
        "stable-sources-producer-linux",
        "Install pinned qualification tools",
        Qualification,
        "token",
        "Accepted qualification: https://github.com/tailrocks/velnor-new/issues/3591#issuecomment-7533094612",
        "qualification-stable-sources-producer-linux-install-pinned-qualification-tools.json"
    ),
    entry!(
        "qualification/qualification.yml",
        "stable-sources-linux-warm",
        "Install pinned qualification tools",
        Qualification,
        "token",
        "Accepted qualification: https://github.com/tailrocks/velnor-new/issues/3591#issuecomment-7533094612",
        "qualification-stable-sources-linux-warm-install-pinned-qualification-tools.json"
    ),
    entry!(
        "qualification/qualification.yml",
        "stable-sources-linux-warm",
        "Fetch exact source artifact metadata",
        Qualification,
        "token",
        "Accepted qualification: https://github.com/tailrocks/velnor-new/issues/3591#issuecomment-7533094612",
        "qualification-stable-sources-linux-warm-fetch-exact-source-artifact-metadata.json"
    ),
    entry!(
        "qualification/qualification.yml",
        "stable-sources-linux-cold",
        "Install pinned qualification tools",
        Qualification,
        "token",
        "Accepted qualification: https://github.com/tailrocks/velnor-new/issues/3591#issuecomment-7533094612",
        "qualification-stable-sources-linux-cold-install-pinned-qualification-tools.json"
    ),
    entry!(
        "velnor-new/qualification.yml",
        "oidc-hosted",
        "Require OIDC request URL",
        Qualification,
        "provenance",
        "Accepted qualification: https://github.com/tailrocks/velnor-new/issues/3591#issuecomment-7533094612",
        "qualification-oidc-hosted-require-oidc-request-url.json"
    ),
    entry!(
        "velnor-new/qualification.yml",
        "oidc-scale-set",
        "Require OIDC request URL",
        Qualification,
        "provenance",
        "Accepted qualification: https://github.com/tailrocks/velnor-new/issues/3591#issuecomment-7533094612",
        "qualification-oidc-scale-set-require-oidc-request-url.json"
    ),
    entry!(
        "velnor-new/qualification.yml",
        "cancel-service-check",
        "Check the cancelled runs",
        Qualification,
        "token",
        "Accepted qualification: https://github.com/tailrocks/velnor-new/issues/3591#issuecomment-7533094612",
        "qualification-cancel-service-check-check-the-cancelled-runs.json"
    ),
    entry!(
        "velnor-new/qualification.yml",
        "cancel-service-hosted",
        "Cancel the run mid-step",
        Qualification,
        "token",
        "Accepted qualification: https://github.com/tailrocks/velnor-new/issues/3591#issuecomment-7533094612",
        "qualification-cancel-service-hosted-cancel-the-run-mid-step.json"
    ),
    entry!(
        "velnor-new/qualification.yml",
        "cancel-service-scale-set",
        "Cancel the run mid-step",
        Qualification,
        "token",
        "Accepted qualification: https://github.com/tailrocks/velnor-new/issues/3591#issuecomment-7533094612",
        "qualification-cancel-service-scale-set-cancel-the-run-mid-step.json"
    ),
    entry!(
        "velnor-new/qualification.yml",
        "stable-sources-producer-linux",
        "Install pinned qualification tools",
        Qualification,
        "token",
        "Accepted qualification: https://github.com/tailrocks/velnor-new/issues/3591#issuecomment-7533094612",
        "qualification-stable-sources-producer-linux-install-pinned-qualification-tools.json"
    ),
    entry!(
        "velnor-new/qualification.yml",
        "stable-sources-linux-warm",
        "Install pinned qualification tools",
        Qualification,
        "token",
        "Accepted qualification: https://github.com/tailrocks/velnor-new/issues/3591#issuecomment-7533094612",
        "qualification-stable-sources-linux-warm-install-pinned-qualification-tools.json"
    ),
    entry!(
        "velnor-new/qualification.yml",
        "stable-sources-linux-warm",
        "Fetch exact source artifact metadata",
        Qualification,
        "token",
        "Accepted qualification: https://github.com/tailrocks/velnor-new/issues/3591#issuecomment-7533094612",
        "qualification-stable-sources-linux-warm-fetch-exact-source-artifact-metadata.json"
    ),
    entry!(
        "velnor-new/qualification.yml",
        "stable-sources-linux-cold",
        "Install pinned qualification tools",
        Qualification,
        "token",
        "Accepted qualification: https://github.com/tailrocks/velnor-new/issues/3591#issuecomment-7533094612",
        "qualification-stable-sources-linux-cold-install-pinned-qualification-tools.json"
    ),
    entry!(
        "qualification/tag-ruleset-drift.yml",
        "tag-ruleset-drift",
        "Check tag immutability rulesets",
        Ruleset,
        "token",
        "Accepted ruleset check: https://github.com/tailrocks/velnor-new/issues/3591#issuecomment-7532551438",
        "tag-ruleset-drift-tag-ruleset-drift-check-tag-immutability-rulesets.json"
    ),
    entry!(
        "velnor-new/tag-ruleset-drift.yml",
        "tag-ruleset-drift",
        "Check tag immutability rulesets",
        Ruleset,
        "token",
        "Accepted ruleset check: https://github.com/tailrocks/velnor-new/issues/3591#issuecomment-7532551438",
        "tag-ruleset-drift-tag-ruleset-drift-check-tag-immutability-rulesets.json"
    ),
];

pub(crate) fn entries() -> impl Iterator<Item = &'static Exception> {
    EXCEPTIONS
        .iter()
        .chain(crate::job_trust_boundary_image_exceptions::IMAGE_EXCEPTIONS)
        .chain(crate::job_trust_boundary_assets_exceptions::ASSETS_EXCEPTIONS)
                .chain(crate::job_trust_boundary_repository_exceptions::REPOSITORY_EXCEPTIONS)
}

fn violation(entry: &Exception, check: Check) -> Option<String> {
    if check == Check::Secret {
        return matches!(entry.guard, Guard::Ruleset | Guard::ImagePublish)
            .then(|| secret_violation(entry.job, entry.step));
    }
    let why = match entry.violation {
        "provenance" => PROVENANCE_VIOLATION,
        "token" => "carries a token",
        _ => return None,
    };
    if matches!(entry.guard, Guard::BuildAssets) {
        return Some(format!("{}: reusable workflow {why}", entry.job));
    }
    Some(format!("{}: \"{}\" {why}", entry.job, entry.step))
}

const DEFAULT_REF: &str =
    "github.ref == format('refs/heads/{0}', github.event.repository.default_branch)";

fn ruleset_guard(workflow: &Value, job: &Value, entry: &Exception) -> bool {
    let expected = format!("\x24{{{{ {DEFAULT_REF} }}}}");
    if job["if"] != expected || !job["secrets"].is_null() || holds_provenance_write(job, workflow) {
        return false;
    }
    let inherited = token_reference(&workflow["env"]) || token_reference(&job["env"]);
    let inherited_secret =
        value_references_secret(&workflow["env"]) || value_references_secret(&job["env"]);
    let mut job_fields = job.clone();
    if let Some(fields) = job_fields.as_object_mut() {
        fields.remove("steps");
    }
    if value_references_secret(&job_fields)
        || token_reference(&job_fields)
        || token_reference(&workflow["env"])
        || needs_a_clean_job(&job_fields, inherited, inherited_secret) == Some("carries a token")
    {
        return false;
    }
    let Some(steps) = job["steps"].as_array() else {
        return false;
    };
    let holders: Vec<_> = steps
        .iter()
        .filter(|step| {
            value_references_secret(step)
                || token_reference(step)
                || needs_a_clean_job(step, inherited, inherited_secret) == Some("carries a token")
        })
        .collect();
    holders.len() == 1
        && holders[0]["name"] == entry.step
        && ruleset_operation_guard(holders[0], job, workflow)
}

pub(crate) fn operation_guard(workflow: &Value, entry: &Exception, workflows: &std::path::Path) -> bool {
    let job = &workflow["jobs"][entry.job];
    if matches!(entry.guard, Guard::BuildAssets) {
        return build_assets_guard(job, workflows);
    }
    if matches!(entry.guard, Guard::ImagePublish) {
        return true;
    }
    let Some(steps) = job["steps"].as_array() else {
        return false;
    };
    let matching: Vec<_> = steps
        .iter()
        .filter(|step| step["name"] == entry.step)
        .collect();
    if matching.len() != 1 {
        return false;
    }
    if matches!(entry.guard, Guard::Ruleset)
        && crate::job_trust_boundary_context::unsafe_execution_context(matching[0], job, workflow)
    {
        return false;
    }
    match entry.guard {
        Guard::Qualification => qualification_guard(workflow, job, entry.job),
        Guard::Ruleset => ruleset_guard(workflow, job, entry),
        Guard::BuildAssets | Guard::ImagePublish => false,
    }
}

pub(crate) fn guard(workflow: &Value, entry: &Exception, workflows: &std::path::Path) -> bool {
    the_shape_matches(workflow, entry) && operation_guard(workflow, entry, workflows)
}

pub(crate) fn listed_and_allowed(
    check: Check,
) -> Result<(BTreeSet<String>, BTreeSet<String>), Box<dyn std::error::Error>> {
    let mut listed = BTreeSet::new();
    let mut allowed = BTreeSet::new();
    for entry in entries() {
        let Some(violation) = violation(entry, check) else {
            continue;
        };
        let key = format!("{}: {violation}", entry.workflow);
        let (workflows, file) = crate::job_trust_boundary_view::workflow_location(entry.workflow).ok_or("exception workflow")?;
        let workflow = crate::yaml_tree::document(&fs::read_to_string(workflows.join(file))?)?;
        assert_ne!(entry.reason, "");
        assert!(listed.insert(key.clone()), "duplicate exception: {key}");
        if guard(&workflow, entry, &workflows) {
            allowed.insert(key);
        }
    }
    Ok((listed, allowed))
}
