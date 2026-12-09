// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use serde_json::Value;
use velnor_model::{RepoPath, names_github_runner};

use crate::GenerateError;
use crate::workflow_triggers::parse_workflow;

/// Refuses a GitHub-hosted label that the project wrote. Rendering moves the jobs of the
/// built-in hosted default to a pool and cannot tell a written label from that default.
pub(crate) fn require_no_written_label<'a>(
    written: impl IntoIterator<Item = (&'static str, &'a str)>,
) -> Result<(), GenerateError> {
    match written
        .into_iter()
        .find(|(_, label)| names_github_runner(label))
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

fn hosted_label(value: &Value) -> Option<&str> {
    match value {
        Value::String(text) if text.contains("${{") => text
            .split('\'')
            .skip(1)
            .step_by(2)
            .find(|literal| names_github_runner(literal)),
        Value::String(text) => Some(text.as_str()).filter(|label| names_github_runner(label)),
        Value::Array(items) => items.iter().find_map(hosted_label),
        Value::Object(entries) => entries.values().find_map(hosted_label),
        _ => None,
    }
}
