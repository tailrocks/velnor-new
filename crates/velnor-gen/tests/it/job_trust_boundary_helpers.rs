// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::cell::Cell;

use serde_json::Value;

use crate::job_trust_boundary_fetch::fetch_with_the_signing_key;
use crate::release_plz_run::{refused_configs, release_plz_configs};

const TOKEN_MARKERS: &[&str] = &[
    "github.token",
    "github[",
    "github.*",
    "tojson(github",
    "github_token",
    "gh_token",
    "velnor_app_token",
    "actions_runtime_token",
];
pub(crate) const PROVENANCE_SCOPES: &[&str] = &["id-token", "attestations"];
pub(crate) const PROVENANCE_VIOLATION: &str =
    "runs repository code in a job that holds id-token or attestations write";

pub(crate) fn text(value: &Value) -> String {
    value.to_string()
}

pub(crate) fn token_text(text: &str) -> bool {
    let normalized: String = text
        .to_ascii_lowercase()
        .chars()
        .filter(|character| !character.is_whitespace())
        .collect();
    TOKEN_MARKERS.iter().any(|marker| normalized.contains(marker)) || names_the_github_context(text)
}

/// The whole `github` context holds `github.token`, so `${{ github }}` and `format('{0}', github)` leak it
/// although neither spells a marker. Only a bare `github` inside an expression counts: a property is judged by
/// the markers (`github.token`) and a string literal such as `'github'` is not the context.
fn names_the_github_context(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    let mut rest = lower.as_str();
    while let Some((_, after)) = rest.split_once("${{") {
        let (outside, next) = outside_of_literals(after);
        if bare_github(&outside) {
            return true;
        }
        rest = next;
    }
    false
}

/// The text of one expression with its string literals removed, and what follows its closing `}}`.
/// A `}}` inside a literal does not close it; an unterminated expression runs to the end.
fn outside_of_literals(after: &str) -> (String, &str) {
    let mut outside = String::new();
    let mut literal = false;
    for (at, character) in after.char_indices() {
        if character == '\'' {
            literal = !literal;
        } else if !literal && after[at..].starts_with("}}") {
            return (outside, &after[at + 2..]);
        } else if !literal {
            outside.push(character);
        }
    }
    (outside, "")
}

fn bare_github(outside: &str) -> bool {
    let is_id = |character: char| character.is_ascii_alphanumeric() || matches!(character, '_' | '-' | '.');
    outside.match_indices("github").any(|(at, word)| {
        let before = outside[..at].chars().next_back();
        let after = outside[at + word.len()..].trim_start().chars().next();
        !before.is_some_and(is_id) && !after.is_some_and(|character| is_id(character) || character == '[')
    })
}

/// A blank value carries nothing: `GH_TOKEN: ""` only removes a token, so it is not a token reference.
fn without_blank_values(value: &Value) -> Value {
    match value {
        Value::Object(fields) => Value::Object(
            fields
                .iter()
                .filter(|(_, field)| *field != "")
                .map(|(key, field)| (key.clone(), without_blank_values(field)))
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.iter().map(without_blank_values).collect()),
        other => other.clone(),
    }
}

pub(crate) fn token_reference(value: &Value) -> bool {
    token_text(&text(&without_blank_values(value)))
}

fn names_a_token_output(text: &str) -> bool {
    let normalized: String = text
        .to_ascii_lowercase()
        .chars()
        .filter(|character| !character.is_whitespace())
        .collect();
    let is_id = |character: char| character.is_ascii_alphanumeric() || matches!(character, '_' | '-');
    normalized.match_indices(".outputs.").any(|(at, marker)| {
        let before = &normalized[..at];
        let id_start = before.rfind(|character| !is_id(character)).map_or(0, |index| index + 1);
        let source = &before[..id_start];
        let output: String = normalized[at + marker.len()..].chars().take_while(|character| is_id(*character)).collect();
        (source.ends_with("steps.") || source.ends_with("needs.")) && output.contains("token")
    })
}

fn step_values_name_a_token_output(step: &Value) -> bool {
    ["env", "with", "run"].iter().any(|key| names_a_token_output(&text(&step[*key])))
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

thread_local! {
    static COMMAND_LAYER_ONLY: Cell<bool> = const { Cell::new(false) };
}

pub(crate) fn command_layer_only<T>(body: impl FnOnce() -> T) -> T {
    let before = COMMAND_LAYER_ONLY.replace(true);
    let result = body();
    COMMAND_LAYER_ONLY.set(before);
    result
}

fn safe_run(step: &Value) -> bool {
    let run = step["run"].as_str().unwrap_or_default();
    !run.is_empty()
        && (crate::job_trust_boundary_scripts::safe_generated_invocation(step)
            || crate::job_trust_boundary_scripts::safe_release_plz_archive(run)
            || crate::job_trust_boundary_scripts::safe_release_helper_script(run)
            || crate::job_trust_boundary_scripts::safe_renderer_script(run)
            || crate::job_trust_boundary_scripts::safe_echo(run)
            || crate::job_trust_boundary_scripts::safe_checksum_generation(run))
}

fn command_layer_runs_repository_code(step: &Value) -> bool {
    let run = step["run"].as_str().unwrap_or_default();
    let uses = step["uses"].as_str().unwrap_or_default();
    (!run.is_empty() && !safe_run(step))
        || uses.starts_with("./")
        || uses.split('@').next().is_some_and(|name| name.trim().trim_end_matches('/').eq_ignore_ascii_case("docker/build-push-action"))
}

pub(crate) fn runs_repository_code(step: &Value) -> bool {
    if COMMAND_LAYER_ONLY.get() {
        return command_layer_runs_repository_code(step);
    }
    let known_kind = match (step["run"].is_string(), step["uses"].is_string()) {
        (true, false) => safe_run(step),
        (false, true) => true,
        _ => false,
    };
    !(known_kind && crate::job_trust_boundary_shapes::has_plumbing_shape(step))
}

pub(crate) fn calls_repository_workflow(job: &Value) -> bool {
    job["uses"].is_string()
}

pub(crate) fn holds_provenance_write(job: &Value, workflow: &Value) -> bool {
    let permissions = if job["permissions"].is_null() {
        &workflow["permissions"]
    } else {
        &job["permissions"]
    };
    if permissions.is_null() {
        return false;
    }
    if let Some(permissions) = permissions.as_str() {
        return permissions != "read-all";
    }
    if !permissions.is_object() {
        return true;
    }
    PROVENANCE_SCOPES.iter().any(|scope| {
        let permission = &permissions[scope];
        !permission.is_null() && permission != "read" && permission != "none"
    })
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
    inherited_token: bool,
    inherited_secret: bool,
) -> Option<&'static str> {
    if token_reference(step)
        || step_values_name_a_token_output(step)
        || inherited_token
        || field_references_secret(step)
        || inherited_secret
    {
        return Some("carries a token");
    }
    None
}

/// A refusal of the release-plz config holds only until a step that may write the workspace: a checkout, an
/// artifact download, an extraction or any unknown step can replace the refused file. Only an echo and an exact
/// generated helper invocation (the app-token mint and revoke between the refusal and release-plz) are known not to.
fn leaves_the_workspace_alone(step: &Value) -> bool {
    let run = step["run"].as_str().unwrap_or_default();
    step["uses"].is_null()
        && !run.is_empty()
        && (crate::job_trust_boundary_scripts::safe_generated_invocation(step)
            || crate::job_trust_boundary_scripts::safe_echo(run))
}

pub(crate) fn steps_with_code<'a>(job: &'a Value, workflow: &Value) -> Vec<(&'a Value, bool)> {
    let mut refused: Vec<(String, Value)> = Vec::new();
    let mut steps = Vec::new();
    for step in job["steps"].as_array().map_or(&[][..], Vec::as_slice) {
        let moved = in_another_directory(step, job, workflow);
        steps.push((
            step,
            runs_repository_code(step)
                || crate::job_trust_boundary_context::unsafe_execution_context(step, job, workflow)
                || runs_unrefused_release_plz(step, &refused, moved)
                || fetch_with_the_signing_key(job, step, workflow),
        ));
        if !leaves_the_workspace_alone(step) {
            refused.clear();
        }
        if !moved
            && !crate::job_trust_boundary_context::unsafe_execution_context(step, job, workflow)
            && crate::job_trust_boundary_scripts::safe_generated_invocation(step)
            && (step["continue-on-error"].is_null() || step["continue-on-error"] == false)
        {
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

/// A string that opens an expression and names `secrets` anywhere is a secret reference. The text is not parsed:
/// a `}}` inside a string literal, a function call, a parenthesis, an index or an unterminated expression
/// cannot hide the name, and an unterminated `${{` fails closed whatever it says.
fn expression_references_secret(value: &str) -> bool {
    let Some((_, last)) = value.rsplit_once("${{") else {
        return false;
    };
    let normalized: String = value
        .to_ascii_lowercase()
        .chars()
        .filter(|character| !character.is_whitespace())
        .collect();
    normalized.contains("secrets") || !last.contains("}}")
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

pub(crate) fn callers_grants_write(job: &Value, workflow: &Value) -> bool {
    let permissions = if job["permissions"].is_null() {
        &workflow["permissions"]
    } else {
        &job["permissions"]
    };
    match permissions {
        Value::String(value) => value != "read-all",
        Value::Object(scopes) => scopes.values().any(|scope| scope != "read" && scope != "none"),
        _ => true,
    }
}
