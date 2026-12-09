// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use serde_json::Value;

use crate::job_trust_boundary_exception_guards::build_assets_guard;
use crate::job_trust_boundary_exception_shape::the_shape_matches;

/// The class of a violation: what the job holds that repository code must not meet.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Class {
    /// A token step follows repository code in the same job.
    Token,
    /// A job that holds a write permission runs repository code.
    Write,
    /// A job that references a secret runs repository code.
    Secret,
}

/// An exception accepts every violation of its class in one job, and only while the whole job (its workflow
/// header, every step in order and the jobs it needs) equals the reviewed shape. There is no step-level exception.
pub(crate) struct Exception {
    pub(crate) workflow: &'static str,
    pub(crate) job: &'static str,
    pub(crate) class: Class,
    pub(crate) reason: &'static str,
    pub(crate) shape: &'static str,
}

pub(crate) fn entries() -> impl Iterator<Item = &'static Exception> {
    crate::job_trust_boundary_job_exceptions::JOB_EXCEPTIONS
        .iter()
        .chain(crate::job_trust_boundary_job_exceptions::QUALIFICATION_EXCEPTIONS)
}

/// The identity of an exception and of a found violation: the workflow id and the job.
pub(crate) fn job_key(workflow: &str, job: &str) -> String {
    format!("{workflow}: {job}")
}

/// The jobs of the violations found in one workflow; a violation line starts with `job: `.
pub(crate) fn found_jobs(workflow: &str, violations: &[String]) -> BTreeSet<String> {
    violations
        .iter()
        .filter_map(|line| line.split_once(": ").map(|(job, _)| job_key(workflow, job)))
        .collect()
}

pub(crate) fn operation_guard(workflow: &Value, entry: &Exception, workflows: &Path) -> bool {
    let job = &workflow["jobs"][entry.job];
    if job["uses"].is_string() {
        return build_assets_guard(job, workflows);
    }
    job["steps"].is_array()
}

pub(crate) fn guard(workflow: &Value, entry: &Exception, workflows: &Path) -> bool {
    the_shape_matches(workflow, entry) && operation_guard(workflow, entry, workflows)
}

/// The jobs listed for a class, and those of them whose whole job still equals the reviewed shape.
pub(crate) fn listed_and_allowed(
    class: Class,
) -> Result<(BTreeSet<String>, BTreeSet<String>), Box<dyn std::error::Error>> {
    let mut listed = BTreeSet::new();
    let mut allowed = BTreeSet::new();
    for entry in entries().filter(|entry| entry.class == class) {
        let key = job_key(entry.workflow, entry.job);
        let (workflows, file) = crate::job_trust_boundary_view::workflow_location(entry.workflow).ok_or("exception workflow")?;
        let workflow = crate::yaml_tree::document(&fs::read_to_string(workflows.join(file))?)?;
        assert_ne!(entry.reason, "");
        assert!(listed.insert(key.clone()), "duplicate exception: {key} {class:?}");
        if guard(&workflow, entry, &workflows) {
            allowed.insert(key);
        }
    }
    Ok((listed, allowed))
}

/// The three scans over one (possibly changed) workflow against the exceptions listed for it: every found job
/// must be listed and still match its shape, and every listed job of a class must still be found.
type Scan = fn(&str) -> Result<Vec<String>, Box<dyn std::error::Error>>;

pub(crate) fn workflow_verdict(rel: &str, workflow: &Value, workflows: &Path) -> Result<(), String> {
    let text = workflow.to_string();
    crate::job_trust_boundary_location::in_workflow(rel, || verdict_of_text(rel, workflow, workflows, &text))
}

fn verdict_of_text(rel: &str, workflow: &Value, workflows: &Path, text: &str) -> Result<(), String> {
    let scans: [(Class, Scan); 3] = [
        (Class::Token, crate::job_trust_boundary::violations),
        (Class::Secret, crate::job_trust_boundary::secret_job_violations),
        (Class::Write, crate::job_trust_boundary_credential::write_job_violations),
    ];
    for (class, scan) in scans {
        let found = found_jobs(rel, &scan(text).map_err(|error| error.to_string())?);
        let (mut listed, mut allowed) = (BTreeSet::new(), BTreeSet::new());
        for entry in entries().filter(|entry| entry.class == class && entry.workflow == rel) {
            let key = job_key(rel, entry.job);
            listed.insert(key.clone());
            if guard(workflow, entry, workflows) {
                allowed.insert(key);
            }
        }
        crate::job_trust_boundary::exception_verdict(&found, &listed, &allowed).map_err(|error| format!("{class:?}: {error}"))?;
    }
    Ok(())
}
