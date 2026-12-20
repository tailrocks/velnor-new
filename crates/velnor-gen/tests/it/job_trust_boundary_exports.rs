// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value;

use crate::job_trust_boundary_helpers::runs_repository_code_in_job;

const NON_CREDENTIAL_EXPORTS: &[&str] = &[
    "ACTIONS_RESULTS_URL",
    "MBX_CACHE_DIR",
    "MBX_SHARE_OUT_DIR",
    "G4_ENV",
];
const ENVIRONMENT_WRITES: &[&str] = &[
    "exportvariable",
    "addpath",
    "github_env",
    "github_path",
    "github.env",
    "github.path",
    "set-env",
    "add-path",
];

pub(crate) fn writes_the_job_environment_unreviewed(job_id: &str, step: &Value) -> bool {
    if !runs_repository_code_in_job(job_id, step) {
        return false;
    }
    let script = &step["with"]["script"];
    if !script.is_null()
        && !script
            .as_str()
            .is_some_and(|script| statements(script).all(reviewed_script_statement))
    {
        return true;
    }
    let mut texts = Vec::new();
    for field in [&step["run"], &step["env"], &step["with"]] {
        strings(field, &mut texts);
    }
    texts
        .into_iter()
        .filter(|text| Some(*text) != script.as_str())
        .flat_map(statements)
        .any(|statement| names_an_environment_write(statement) && !reviewed_shell_write(statement))
}

fn strings<'a>(value: &'a Value, found: &mut Vec<&'a str>) {
    match value {
        Value::String(text) => found.push(text),
        Value::Array(items) => items.iter().for_each(|item| strings(item, found)),
        Value::Object(fields) => fields.values().for_each(|field| strings(field, found)),
        _ => {}
    }
}

fn statements(text: &str) -> impl Iterator<Item = &str> {
    text.split(['\n', ';'])
        .map(str::trim)
        .filter(|statement| !statement.is_empty())
}

fn names_an_environment_write(statement: &str) -> bool {
    let flat: String = statement
        .to_ascii_lowercase()
        .chars()
        .filter(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '_' | '.' | '-')
        })
        .collect();
    ENVIRONMENT_WRITES
        .iter()
        .any(|marker| flat.contains(marker))
}

fn plain_literal(text: &str) -> bool {
    let text = text.trim();
    let Some(inner) = text
        .strip_prefix('\'')
        .and_then(|rest| rest.strip_suffix('\''))
        .or_else(|| {
            text.strip_prefix('"')
                .and_then(|rest| rest.strip_suffix('"'))
        })
    else {
        return false;
    };
    !inner.contains(['\'', '"', '`', '\\', '$'])
}

fn non_credential_name(text: &str) -> Option<&str> {
    let name = text
        .trim()
        .strip_prefix('\'')
        .and_then(|rest| rest.strip_suffix('\''))
        .or_else(|| {
            text.trim()
                .strip_prefix('"')
                .and_then(|rest| rest.strip_suffix('"'))
        })?;
    NON_CREDENTIAL_EXPORTS.contains(&name).then_some(name)
}

fn reviewed_script_statement(statement: &str) -> bool {
    if let Some(argument) = statement
        .strip_prefix("console.log(")
        .and_then(|rest| rest.strip_suffix(')'))
    {
        return plain_literal(argument);
    }
    let Some((name, value)) = statement
        .strip_prefix("core.exportVariable(")
        .and_then(|rest| rest.strip_suffix(')'))
        .and_then(|arguments| arguments.split_once(','))
    else {
        return false;
    };
    non_credential_name(name).is_some_and(|name| {
        plain_literal(value) || value.trim().strip_prefix("process.env.") == Some(name)
    })
}

fn plain_path_text(text: &str) -> bool {
    text.replace("$RUNNER_TEMP", "").chars().all(|character| {
        character.is_ascii_alphanumeric() || matches!(character, '_' | '.' | '/' | '-')
    })
}

fn reviewed_shell_write(statement: &str) -> bool {
    let Some((payload, target)) = statement
        .strip_prefix("echo ")
        .and_then(|rest| rest.split_once(" >> "))
    else {
        return false;
    };
    let payload = payload.trim().trim_matches('"');
    match target.trim().trim_matches('"') {
        "$GITHUB_ENV" | "${GITHUB_ENV}" => payload.split_once('=').is_some_and(|(name, value)| {
            NON_CREDENTIAL_EXPORTS.contains(&name) && plain_path_text(value)
        }),
        "$GITHUB_PATH" | "${GITHUB_PATH}" => {
            (payload.starts_with("$RUNNER_TEMP/") && plain_path_text(payload))
                || payload == "/home/linuxbrew/.linuxbrew/bin"
        }
        _ => false,
    }
}
