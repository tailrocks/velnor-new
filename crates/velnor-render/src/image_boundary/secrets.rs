// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::ImageCredential;

use crate::image_publish::{HUB_PULL_TOKEN_ENV, hub_pull_guard};
use crate::pinned_actions::DOCKER_LOGIN;
use crate::rules::{RenderedContainer, RenderedJob, RenderedStep, Value};

use super::{action_name, is_action};

const SECRET_NAMES: &[&str] = &["TOKEN", "PASSWORD", "SECRET", "CREDENTIAL", "AUTH", "KEY"];
const SECRET_EXPRESSIONS: &[&str] = &[
    "secrets.",
    "secrets[",
    "tojson(secrets",
    "github.token",
    "github[",
    "github.*",
    "tojson(github",
    "vars.",
    "app-token",
];

fn text(value: &Value) -> &str {
    match value {
        Value::Text(text) | Value::Expr(text) | Value::BoundedExpr { text, .. } => text,
        Value::Int(_) | Value::Bool(_) => "",
    }
}

fn normalize(raw: &str) -> String {
    raw.to_ascii_lowercase()
        .chars()
        .filter(|character| !character.is_whitespace())
        .collect()
}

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

fn names_bare_context(raw: &str, context: &str) -> bool {
    let is_id = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.');
    let lower = raw.to_ascii_lowercase();
    let mut rest = lower.as_str();
    while let Some((_, after)) = rest.split_once("${{") {
        let (outside, next) = outside_of_literals(after);
        if outside.match_indices(context).any(|(at, word)| {
            let before = outside[..at].chars().next_back();
            let after = outside[at + word.len()..].trim_start().chars().next();
            !before.is_some_and(is_id) && !after.is_some_and(|c| is_id(c) || c == '[')
        }) {
            return true;
        }
        rest = next;
    }
    false
}

fn raw_has_secret_expression(raw: &str, allow_github_token: bool) -> bool {
    let normalized = normalize(raw);
    SECRET_EXPRESSIONS
        .iter()
        .filter(|marker| !(allow_github_token && **marker == "github.token"))
        .any(|marker| normalized.contains(marker))
        || names_bare_context(raw, "github")
        || names_bare_context(raw, "secrets")
}

fn carries_named_pair(name: &str, raw: &str, allow_github_token: bool) -> bool {
    let upper = name.to_ascii_uppercase();
    let secret_expr = raw_has_secret_expression(raw, allow_github_token);
    if allow_github_token && upper == "GITHUB_TOKEN" && normalize(raw) == "${{github.token}}" {
        return false;
    }
    SECRET_NAMES.iter().any(|marker| upper.contains(marker)) || secret_expr
}

pub(super) fn is_login_action(step: &RenderedStep) -> bool {
    action_name(step).is_some_and(|name| name.to_ascii_lowercase().contains("login-action"))
}

fn login_value(value: &Value) -> Option<ImageCredential> {
    match value {
        Value::Expr(expression) => ImageCredential::from_expression(expression),
        _ => None,
    }
}

pub(crate) fn is_hub_pull_login(step: &RenderedStep) -> bool {
    let pinned = format!("{}@{}", DOCKER_LOGIN.action, DOCKER_LOGIN.commit);
    let [(env, Value::Expr(token))] = step.env.as_slice() else {
        return false;
    };
    let [(username, user), (password, Value::Expr(secret))] = step.with.as_slice() else {
        return false;
    };
    step.uses.as_deref() == Some(pinned.as_str())
        && step.run.is_none()
        && step.condition == Some(hub_pull_guard())
        && env == HUB_PULL_TOKEN_ENV
        && username == "username"
        && password == "password"
        && secret == token
        && login_value(user).is_some_and(|user| user.may_be_pull_username())
        && ImageCredential::from_expression(token).is_some_and(|token| token.may_be_pull_token())
}

fn carries_action_login(step: &RenderedStep) -> bool {
    action_name(step).is_some_and(|name| {
        let lower = name.to_ascii_lowercase();
        lower.contains("login-action") || lower.contains("create-github-app-token")
    })
}

fn is_cache_action(step: &RenderedStep) -> bool {
    is_action(step, "actions/cache")
        || is_action(step, "actions/cache/restore")
        || is_action(step, "actions/cache/save")
}

fn step_fields_have_secret(step: &RenderedStep) -> bool {
    step.run
        .as_deref()
        .into_iter()
        .chain(step.condition.as_deref())
        .any(|raw| raw_has_secret_expression(raw, false))
}

fn carries_early_with_secret(step: &RenderedStep) -> bool {
    let cache = is_cache_action(step);
    let checkout = is_action(step, "actions/checkout");
    step.with.iter().any(|(name, value)| {
        let exempt_cache = cache
            && (name.eq_ignore_ascii_case("key") || name.eq_ignore_ascii_case("restore-keys"));
        let exempt_checkout = checkout
            && name.eq_ignore_ascii_case("persist-credentials")
            && matches!(value, Value::Bool(false));
        if exempt_cache || exempt_checkout {
            raw_has_secret_expression(text(value), false)
        } else {
            carries_named_pair(name, text(value), false)
        }
    })
}

pub(super) fn carries_a_secret(step: &RenderedStep) -> bool {
    step.env
        .iter()
        .chain(&step.with)
        .any(|(name, value)| carries_named_pair(name, text(value), false))
        || step_fields_have_secret(step)
        || carries_action_login(step)
}

pub(super) fn carries_early_oci_secret(step: &RenderedStep, allow_github_token: bool) -> bool {
    step.env
        .iter()
        .any(|(name, value)| carries_named_pair(name, text(value), allow_github_token))
        || carries_early_with_secret(step)
        || step_fields_have_secret(step)
        || carries_action_login(step)
}

fn container_has_secret(container: &RenderedContainer) -> bool {
    raw_has_secret_expression(&container.image, false)
        || container
            .options
            .as_deref()
            .is_some_and(|options| raw_has_secret_expression(options, false))
        || container
            .env
            .iter()
            .any(|(name, value)| carries_named_pair(name, value, false))
}

pub(super) fn job_env_or_container_has_secret(job: &RenderedJob) -> bool {
    job.env
        .iter()
        .any(|(name, value)| carries_named_pair(name, text(value), false))
        || job.container.as_ref().is_some_and(container_has_secret)
        || job
            .services
            .iter()
            .any(|(_, service)| container_has_secret(service))
}
