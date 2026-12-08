// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value;

use crate::job_trust_boundary_fetch::fetch_with_the_signing_key;
use crate::release_plz_run::{refused_configs, release_plz_configs};

const SECRET_REFERENCES: [&str; 3] = ["secrets.", "secrets[", "tojson(secrets)"];
const SECRET_MARKERS: &[&str] = &[
    "GITHUB_TOKEN",
    "GH_TOKEN",
    "github.token",
    "ACTIONS_RUNTIME_TOKEN",
];
pub(crate) const PROVENANCE_SCOPES: &[&str] = &["id-token", "attestations"];
pub(crate) const PROVENANCE_VIOLATION: &str =
    "runs repository code in a job that holds id-token or attestations write";
const VERDICT_MARKERS: &[&str] = &[
    "velnor-ci verify",
    "velnor-ci gate",
    "velnor-ci cache check",
    "cache verify",
    "$VELNOR_EXEC\" gate ",
    "$VELNOR_EXEC\" cache check ",
];

pub(crate) fn text(value: &Value) -> String {
    value.to_string()
}

pub(crate) fn single_shell_invocation(run: &str) -> bool {
    if run
        .chars()
        .any(|character| matches!(character, '\n' | '\r' | '`'))
        || run.contains("$(")
    {
        return false;
    }
    let mut quote = None;
    let mut escaped = false;
    for character in run.chars() {
        if escaped {
            escaped = false;
            continue;
        }
        if character == '\\' && quote != Some('\'') {
            escaped = true;
            continue;
        }
        if let Some(open) = quote {
            if character == open {
                quote = None;
            }
            continue;
        }
        match character {
            '\'' | '"' => quote = Some(character),
            ';' | '|' | '&' | '<' | '>' => return false,
            _ => {}
        }
    }
    quote.is_none() && !escaped
}

pub(crate) fn helper_arguments_are_safe(
    arguments: &[String],
    options: &[&str],
    positional: bool,
) -> bool {
    let mut index = 0;
    while index < arguments.len() {
        let argument = &arguments[index];
        if !argument.starts_with("--") {
            if positional && !argument.starts_with('-') {
                index += 1;
                continue;
            }
            return false;
        }
        let (option, inline_value) = argument
            .split_once('=')
            .map_or((argument.as_str(), None), |(option, value)| {
                (option, Some(value))
            });
        let Some(specification) = options.iter().find(|specification| {
            let name: &str = specification
                .split_once(':')
                .map_or(*specification, |(name, _)| name);
            if name.ends_with("=*") {
                name.trim_end_matches("=*") == option
            } else if name.ends_with('=') {
                name.trim_end_matches('=') == option
            } else {
                name == option
            }
        }) else {
            return false;
        };
        if let Some((_, arity)) = specification.split_once(':') {
            let count = arity.parse::<usize>().unwrap_or_default();
            let Some(end) = index.checked_add(count + 1) else {
                return false;
            };
            let Some(values) = arguments.get(index + 1..end) else {
                return false;
            };
            if inline_value.is_some()
                || values.is_empty()
                || values
                    .iter()
                    .any(|value| value.is_empty() || value.starts_with("--"))
            {
                return false;
            }
            index = end;
        } else if specification.ends_with("=*") {
            let values = if inline_value.is_some() {
                1
            } else {
                let mut end = index + 1;
                while end < arguments.len() && !arguments[end].starts_with("--") {
                    end += 1;
                }
                end - index - 1
            };
            if values == 0 {
                return false;
            }
            index += values + usize::from(inline_value.is_none());
        } else if specification.ends_with('=') {
            if inline_value.is_some_and(str::is_empty) {
                return false;
            }
            if inline_value.is_some() {
                index += 1;
            } else if arguments
                .get(index + 1)
                .is_some_and(|value| !value.starts_with("--"))
            {
                index += 2;
            } else {
                return false;
            }
        } else if inline_value.is_some() {
            return false;
        } else {
            index += 1;
        }
    }
    true
}

fn safe_release_plz_invocation(run: &str) -> bool {
    let invocation = run.strip_prefix("true && ").unwrap_or(run);
    let calls = velnor_workflows::invoked(invocation);
    if !single_shell_invocation(invocation) || release_plz_configs(invocation).len() != 1 {
        return false;
    }
    match calls.as_slice() {
        [velnor_workflows::Invoked::Command(_)] => true,
        [velnor_workflows::Invoked::Opaque(words)] => words
            .first()
            .is_some_and(|word| word == "$RUNNER_TEMP/release-plz"),
        _ => false,
    }
}

pub(crate) fn runs_repository_code(step: &Value) -> bool {
    let run = step["run"].as_str().unwrap_or_default();
    (!run.is_empty()
        && !crate::job_trust_boundary_scripts::safe_generated_invocation(step)
        && !crate::job_trust_boundary_scripts::safe_release_plz_archive(run)
        && !crate::job_trust_boundary_scripts::safe_release_helper_script(run)
        && !crate::job_trust_boundary_scripts::safe_renderer_script(run)
        && !crate::job_trust_boundary_scripts::safe_echo(run)
        && !crate::job_trust_boundary_scripts::safe_checksum_generation(run)
        && !safe_release_plz_invocation(run))
        || step["uses"]
            .as_str()
            .is_some_and(|uses| uses.starts_with("./"))
        || (is_docker_build_action(step) && step["with"]["context"] == ".")
}

pub(crate) fn is_docker_build_action(step: &Value) -> bool {
    step["uses"]
        .as_str()
        .is_some_and(|uses| uses.split('@').next() == Some("docker/build-push-action"))
}

pub(crate) fn calls_repository_workflow(job: &Value) -> bool {
    job["uses"].is_string()
}

pub(crate) fn holds_provenance_write(job: &Value) -> bool {
    PROVENANCE_SCOPES
        .iter()
        .any(|scope| job["permissions"][scope] == "write")
}

fn in_another_directory(step: &Value, job: &Value, workflow: &Value) -> bool {
    !step["working-directory"].is_null()
        || !job["defaults"]["run"]["working-directory"].is_null()
        || !workflow["defaults"]["run"]["working-directory"].is_null()
}

fn condition_requires_success(condition: &Value) -> bool {
    normalized_condition(condition).as_deref() == Some("success()")
}

fn condition_is_newest(condition: &Value) -> bool {
    normalized_condition(condition).as_deref() == Some("steps.newest.outputs.newest=='true'")
}

fn normalized_condition(condition: &Value) -> Option<String> {
    if condition.is_null() {
        return Some("success()".to_owned());
    }
    let condition = condition.as_str()?;
    Some(
        condition
            .trim()
            .strip_prefix("${{")
            .and_then(|condition| condition.strip_suffix("}}"))
            .unwrap_or(condition)
            .to_ascii_lowercase()
            .chars()
            .filter(|character| !character.is_whitespace())
            .collect::<String>(),
    )
}

fn runs_unrefused_release_plz(step: &Value, refused: &[(String, Value)], moved: bool) -> bool {
    let run = step["run"].as_str().unwrap_or_default();
    let renderer_script = crate::job_trust_boundary_scripts::safe_release_plz_script(run);
    release_plz_configs(run).iter().any(|config| {
        moved
            || config.as_ref().is_none_or(|path| {
                !refused.iter().any(|(refused_path, condition)| {
                    let condition_proves_success = (condition_requires_success(condition)
                        && condition_requires_success(&step["if"]))
                        || (renderer_script
                            && condition_is_newest(condition)
                            && condition_is_newest(&step["if"]));
                    refused_path == path && *condition == step["if"] && condition_proves_success
                })
            })
    })
}

pub(crate) fn needs_a_clean_job(
    step: &Value,
    inherited: &str,
    inherited_secret: bool,
) -> Option<&'static str> {
    let own = text(step);
    if SECRET_MARKERS
        .iter()
        .any(|marker| own.contains(marker) || inherited.contains(marker))
        || field_references_secret(step)
        || inherited_secret
    {
        return Some("carries a token");
    }
    let run = step["run"].as_str().unwrap_or_default();
    if VERDICT_MARKERS.iter().any(|marker| run.contains(marker)) {
        return Some("produces a verdict");
    }
    None
}

pub(crate) fn steps_with_code<'a>(job: &'a Value, workflow: &Value) -> Vec<(&'a Value, bool)> {
    let mut refused: Vec<(String, Value)> = Vec::new();
    let mut steps = Vec::new();
    for step in job["steps"].as_array().map_or(&[][..], Vec::as_slice) {
        let moved = in_another_directory(step, job, workflow);
        steps.push((
            step,
            runs_repository_code(step)
                || runs_unrefused_release_plz(step, &refused, moved)
                || fetch_with_the_signing_key(job, step),
        ));
        if !moved && (step["continue-on-error"].is_null() || step["continue-on-error"] == false) {
            let condition = step["if"].clone();
            refused.extend(
                refused_configs(step["run"].as_str().unwrap_or_default())
                    .into_iter()
                    .map(|path| (path, condition.clone())),
            );
        }
    }
    steps
}

pub(crate) fn secret_violation(job: &str, step: &str) -> String {
    format!("{job}: references a secret and runs repository code in \"{step}\"")
}

fn expression_references_secret(value: &str) -> bool {
    let mut remaining = value;
    while let Some((_, expression)) = remaining.split_once("${{") {
        let Some((expression, rest)) = expression.split_once("}}") else {
            return false;
        };
        let normalized = expression.to_ascii_lowercase().replace(' ', "");
        if SECRET_REFERENCES
            .iter()
            .any(|form| normalized.contains(form))
        {
            return true;
        }
        remaining = rest;
    }
    false
}

pub(crate) fn field_references_secret(value: &Value) -> bool {
    match value {
        Value::Object(fields) => fields.iter().any(|(key, value)| {
            (["env", "with", "run", "if"].contains(&key.as_str()) && value_references_secret(value))
                || field_references_secret(value)
        }),
        Value::Array(values) => values.iter().any(field_references_secret),
        _ => false,
    }
}

pub(crate) fn value_references_secret(value: &Value) -> bool {
    match value {
        Value::String(value) => expression_references_secret(value),
        Value::Array(values) => values.iter().any(value_references_secret),
        Value::Object(fields) => fields.values().any(value_references_secret),
        _ => false,
    }
}
