// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value;
use velnor_render::RELEASE_PLZ_TOOLCHAIN;

use crate::release_token_argv::commands;

const STEP_KEYS: [&str; 6] = ["name", "id", "if", "env", "run", "continue-on-error"];
const LAUNCHERS: [&str; 2] = ["velnor-ci ", ". \"$VELNOR_EXEC\" "];
const REVOKE_CONDITION: &str = "${{ always() && steps.app.outputs.token != '' }}";
const SOURCES_CACHE: &str = "${{ runner.temp }}/velnor-sources/";
const VERSION_PREFIX: &str = "echo \"version=${REF_NAME#";
const VERSION_SUFFIX: &str = "}\" >> \"$GITHUB_OUTPUT\"";

#[derive(Clone, Copy)]
enum Val {
    Exact(&'static str),
    Context,
    Reference,
    Token,
    TokenOrGithub,
    SourcesCache,
}

#[derive(Clone, Copy)]
enum Cond {
    Free,
    Exact(&'static str),
}

struct Shape {
    words: &'static [&'static str],
    env: &'static [(&'static str, Val)],
    optional: &'static [(&'static str, Val)],
    condition: Cond,
    tolerant: bool,
}

const API: (&str, Val) = ("VELNOR_API_URL", Val::Exact("${{ github.api_url }}"));
const REPOSITORY: (&str, Val) = ("REPOSITORY", Val::Context);
const COMMIT: (&str, Val) = ("COMMIT", Val::Context);
const TOKEN: (&str, Val) = ("GITHUB_TOKEN", Val::TokenOrGithub);

const SHAPES: [Shape; 11] = [
    Shape {
        words: &["app-token"],
        env: &[API, ("VELNOR_APP_CLIENT_ID", Val::Reference), ("VELNOR_APP_PRIVATE_KEY", Val::Reference)],
        optional: &[("OWNER", Val::Exact("${{ github.repository_owner }}")), ("REPOSITORY", Val::Exact("${{ github.event.repository.name }}"))],
        condition: Cond::Free,
        tolerant: false,
    },
    Shape {
        words: &["fetch"],
        env: &[API, ("VELNOR_PRIVATE_TOKEN", Val::Token), ("VELNOR_SERVER_URL", Val::Exact("${{ github.server_url }}"))],
        optional: &[("CARGO_HOME", Val::SourcesCache)],
        condition: Cond::Free,
        tolerant: false,
    },
    Shape {
        words: &["fetch-assets"],
        env: &[API, ("VELNOR_PRIVATE_TOKEN", Val::Token)],
        optional: &[],
        condition: Cond::Free,
        tolerant: false,
    },
    Shape {
        words: &["revoke-token"],
        env: &[API, ("VELNOR_APP_TOKEN", Val::Token)],
        optional: &[],
        condition: Cond::Exact(REVOKE_CONDITION),
        tolerant: true,
    },
    Shape {
        words: &["release", "record"],
        env: &[COMMIT, TOKEN, REPOSITORY],
        optional: &[("RUSTUP_TOOLCHAIN", Val::Exact(RELEASE_PLZ_TOOLCHAIN))],
        condition: Cond::Free,
        tolerant: false,
    },
    Shape {
        words: &["release", "family-tag"],
        env: &[COMMIT, TOKEN, REPOSITORY],
        optional: &[("PUSHED_TAG", Val::Context)],
        condition: Cond::Free,
        tolerant: false,
    },
    Shape {
        words: &["release", "publish"],
        env: &[TOKEN, REPOSITORY, ("TAG", Val::Context)],
        optional: &[],
        condition: Cond::Free,
        tolerant: true,
    },
    Shape {
        words: &["release-gate"],
        env: &[COMMIT, TOKEN, REPOSITORY],
        optional: &[],
        condition: Cond::Free,
        tolerant: false,
    },
    Shape {
        words: &["image", "gate"],
        env: &[COMMIT, TOKEN, REPOSITORY],
        optional: &[],
        condition: Cond::Free,
        tolerant: false,
    },
    Shape {
        words: &["sources", "stage"],
        env: &[],
        optional: &[],
        condition: Cond::Free,
        tolerant: false,
    },
    Shape {
        words: &["exit"],
        env: &[],
        optional: &[],
        condition: Cond::Free,
        tolerant: false,
    },
];

fn segment(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
}

fn expression(text: &str) -> Option<&str> {
    text.strip_prefix("${{ ")?.strip_suffix(" }}")
}

fn path(text: &str) -> bool {
    text.split('.').all(segment)
}

fn value_matches(value: Val, text: &str, mints: &[String]) -> bool {
    let inner = expression(text);
    match value {
        Val::Exact(exact) => text == exact,
        Val::Context => inner
            .and_then(|inner| inner.split_once('.'))
            .is_some_and(|(context, rest)| ["github", "needs", "runner", "vars"].contains(&context) && path(rest)),
        Val::Reference => inner
            .and_then(|inner| inner.split_once('.'))
            .is_some_and(|(context, name)| ["secrets", "vars"].contains(&context) && segment(name)),
        Val::Token => token_of_a_mint(text, mints),
        Val::TokenOrGithub => token_of_a_mint(text, mints) || text == "${{ github.token }}",
        Val::SourcesCache => text.strip_prefix(SOURCES_CACHE).is_some_and(segment),
    }
}

fn token_of_a_mint(text: &str, mints: &[String]) -> bool {
    expression(text)
        .and_then(|inner| inner.strip_prefix("steps."))
        .and_then(|rest| rest.strip_suffix(".outputs.token"))
        .is_some_and(|id| mints.iter().any(|mint| mint == id))
}

fn environment_matches(step: &Value, shape: &Shape, mints: &[String]) -> bool {
    let env = step["env"].as_object();
    let given = env.map_or(0, serde_json::Map::len);
    let matched = |list: &[(&str, Val)]| {
        list.iter()
            .filter_map(|(key, value)| env?.get(*key).map(|actual| (value, actual)))
            .map(|(value, actual)| actual.as_str().is_some_and(|text| value_matches(*value, text, mints)))
            .collect::<Vec<bool>>()
    };
    let required = matched(shape.env);
    let optional = matched(shape.optional);
    required.len() == shape.env.len()
        && required.iter().chain(&optional).all(|ok| *ok)
        && given == required.len() + optional.len()
}

fn plain_argument(word: &str) -> bool {
    let mut chars = word.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '$' if !chars.peek().is_some_and(|next| next.is_ascii_uppercase() || *next == '_') => return false,
            '`' | '\\' | '\n' | '\r' => return false,
            _ => {}
        }
    }
    true
}

fn arguments_match(run: &str, shape: &Shape) -> bool {
    let rest = LAUNCHERS.iter().find_map(|launcher| run.strip_prefix(launcher));
    let text = match (rest, shape.words) {
        (_, ["exit"]) => run,
        (Some(rest), _) => rest,
        (None, _) => return false,
    };
    let Some(mut parsed) = commands(text) else { return false };
    if parsed.len() != 1 {
        return false;
    }
    let words = parsed.remove(0);
    words.len() >= shape.words.len()
        && words.iter().zip(shape.words).all(|(word, expected)| word == expected)
        && words[shape.words.len()..].iter().all(|word| plain_argument(word))
        && !run.contains("${{")
}

fn condition_matches(step: &Value, shape: &Shape) -> bool {
    match (shape.condition, step["if"].as_str()) {
        (Cond::Exact(exact), Some(text)) => text == exact,
        (Cond::Exact(_), None) => false,
        (Cond::Free, None) => step.get("if").is_none(),
        (Cond::Free, Some(text)) => expression(text).is_some(),
    }
}

fn version_step(step: &Value) -> bool {
    let tag = step["run"]
        .as_str()
        .and_then(|run| run.strip_prefix(VERSION_PREFIX))
        .and_then(|rest| rest.strip_suffix(VERSION_SUFFIX));
    tag.is_some_and(|tag| tag.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-')))
        && step["env"].as_object().is_some_and(|env| env.len() == 1)
        && step["env"]["REF_NAME"] == "${{ github.ref_name }}"
}

pub(crate) fn window_step_is_exact(step: &Value, mints: &[String]) -> bool {
    let Some(keys) = step.as_object() else { return false };
    if !keys.keys().all(|key| STEP_KEYS.contains(&key.as_str())) || !step["name"].is_string() {
        return false;
    }
    let Some(run) = step["run"].as_str() else { return false };
    if version_step(step) {
        return true;
    }
    SHAPES.iter().any(|shape| {
        arguments_match(run, shape)
            && environment_matches(step, shape, mints)
            && condition_matches(step, shape)
            && (step["continue-on-error"] == true) == shape.tolerant
            && (step.get("continue-on-error").is_none() || shape.tolerant)
            && (shape.words != ["exit"] || run == "exit 1")
    })
}
