// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use serde_json::Value;
use velnor_model::{PRIVATE_SOURCES_JOB, RepoPath, RustCiConfig, names_known_github_runner};

use crate::workflow_triggers::parse_workflow;
use crate::{GenerateError, PrivateSourcesRefusal};

pub(crate) fn require_no_written_label<'a>(
    written: impl IntoIterator<Item = (&'static str, &'a str)>,
) -> Result<(), GenerateError> {
    match written
        .into_iter()
        .find(|(_, label)| names_known_github_runner(label))
    {
        Some((key, label)) => Err(GenerateError::HostedLabelWritten {
            key,
            label: label.to_owned(),
        }),
        None => Ok(()),
    }
}

pub(crate) fn require_no_hosted_runner(
    files: &BTreeMap<RepoPath, String>,
) -> Result<(), GenerateError> {
    for (path, text) in files
        .iter()
        .filter(|(path, _)| path.as_str().starts_with(".github/workflows/"))
    {
        let refuse = |job: &str, label: &str| GenerateError::HostedRunnerRefused {
            workflow: path.clone(),
            job: job.to_owned(),
            label: label.to_owned(),
        };
        let document = parse_workflow(text).ok_or_else(|| refuse("(unreadable)", "(unknown)"))?;
        for (id, job) in document["jobs"].as_object().into_iter().flatten() {
            if let Some(uses) = job["uses"].as_str()
                && !files
                    .keys()
                    .any(|file| uses.strip_prefix("./") == Some(file.as_str()))
            {
                return Err(GenerateError::ReusableCallRefused {
                    workflow: path.clone(),
                    job: id.clone(),
                    uses: uses.to_owned(),
                });
            }
            let runs_on = &job["runs-on"];
            let mut values = vec![runs_on];
            if runs_on
                .as_str()
                .is_some_and(|text| text.contains("matrix."))
            {
                values.push(&job["strategy"]["matrix"]);
            }
            if let Some(label) = values.into_iter().find_map(hosted_label) {
                return Err(refuse(id, label));
            }
        }
    }
    Ok(())
}

pub(crate) fn require_own_producer_pool(
    files: &BTreeMap<RepoPath, String>,
    config: &RustCiConfig,
    workflow_labels: &[String],
) -> Result<(), GenerateError> {
    let Some(sources) = config
        .private_sources
        .as_ref()
        .filter(|sources| sources.handoff().is_some())
    else {
        return Ok(());
    };
    let producer = sources.producer_runner();
    let label = producer.as_str();
    let declared_self_hosted = config.hosted_runners.declares_self_hosted(label)
        || workflow_labels
            .iter()
            .any(|declared| declared.eq_ignore_ascii_case(label));
    if names_known_github_runner(label) && !declared_self_hosted {
        return Ok(());
    }
    for (path, text) in files
        .iter()
        .filter(|(path, _)| path.as_str().starts_with(".github/workflows/"))
    {
        let Some(document) = parse_workflow(text) else {
            continue;
        };
        let jobs = document["jobs"].as_object();
        if !jobs.is_some_and(|jobs| jobs.contains_key(PRIVATE_SOURCES_JOB.as_str())) {
            continue;
        }
        for (id, job) in jobs.into_iter().flatten() {
            if opens_sources(job)
                && (names(&job["runs-on"], label) || names(&job["strategy"]["matrix"], label))
            {
                return Err(GenerateError::PrivateSources(
                    PrivateSourcesRefusal::ProducerSharesPool {
                        workflow: path.clone(),
                        job: id.clone(),
                        label: label.to_owned(),
                    },
                ));
            }
        }
    }
    Ok(())
}

fn opens_sources(job: &Value) -> bool {
    job["steps"].as_array().into_iter().flatten().any(|step| {
        step["run"]
            .as_str()
            .is_some_and(|run| run.contains(" sources open "))
    })
}

fn names(value: &Value, label: &str) -> bool {
    match value {
        Value::String(text) if text.contains("${{") => text
            .split('\'')
            .skip(1)
            .step_by(2)
            .any(|literal| literal.eq_ignore_ascii_case(label)),
        Value::String(text) => text.eq_ignore_ascii_case(label),
        Value::Array(items) => items.iter().any(|item| names(item, label)),
        Value::Object(entries) => entries.values().any(|entry| names(entry, label)),
        _ => false,
    }
}

fn hosted_label(value: &Value) -> Option<&str> {
    match value {
        Value::String(text) if text.contains("${{") => text
            .split('\'')
            .skip(1)
            .step_by(2)
            .find(|literal| names_known_github_runner(literal)),
        Value::String(text) => Some(text.as_str()).filter(|label| names_known_github_runner(label)),
        Value::Array(items) => items.iter().find_map(hosted_label),
        Value::Object(entries) => entries.values().find_map(hosted_label),
        _ => None,
    }
}
