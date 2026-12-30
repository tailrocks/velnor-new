// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::error::Reason;
use serde::Deserialize;
use velnor_model::{ImageCredential, PrivateSources};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawPrivateSources {
    app_id: String,
    private_key: String,
    environment: Option<String>,
    signing_public_key: Option<String>,
    repositories: Vec<String>,
    runner: Option<String>,
    hold: Option<bool>,
}

pub(crate) fn optional(raw: Option<RawPrivateSources>) -> Result<Option<PrivateSources>, Reason> {
    raw.map(|raw| private_sources(&raw)).transpose()
}

pub(crate) fn private_sources(raw: &RawPrivateSources) -> Result<PrivateSources, Reason> {
    let invalid = |key, value| Reason::InvalidValue { key, value };
    let app_id = context_name(&raw.app_id, "vars")
        .ok_or_else(|| invalid("private_sources.app_id", raw.app_id.clone()))?;
    let private_key = context_name(&raw.private_key, "secrets")
        .filter(|name| !ImageCredential::reserved_for_pull_login(name))
        .ok_or_else(|| invalid("private_sources.private_key", raw.private_key.clone()))?;
    let environment = raw
        .environment
        .as_deref()
        .map(|text| {
            environment_name(text)
                .ok_or_else(|| invalid("private_sources.environment", text.to_owned()))
        })
        .transpose()?;
    let signing_public_key = raw
        .signing_public_key
        .as_deref()
        .map(|text| {
            public_key(text)
                .ok_or_else(|| invalid("private_sources.signing_public_key", text.to_owned()))
        })
        .transpose()?;
    for (key, missing) in [
        ("private_sources.environment", environment.is_none()),
        (
            "private_sources.signing_public_key",
            signing_public_key.is_none(),
        ),
    ] {
        if missing && (environment.is_some() || signing_public_key.is_some()) {
            return Err(invalid(key, String::new()));
        }
    }
    let runner = raw
        .runner
        .clone()
        .map(|text| crate::config_runner::label("private_sources.runner", text))
        .transpose()?;
    let mut owner = None;
    let mut repositories = Vec::new();
    for entry in &raw.repositories {
        let (entry_owner, name) = entry
            .split_once('/')
            .filter(|(owner, name)| slug(owner) && slug(name))
            .ok_or_else(|| invalid("private_sources.repositories", entry.clone()))?;
        if *owner.get_or_insert(entry_owner) != entry_owner || repositories.contains(&name) {
            return Err(invalid("private_sources.repositories", entry.clone()));
        }
        repositories.push(name);
    }
    let owner = owner
        .ok_or_else(|| invalid("private_sources.repositories", "[]".to_owned()))?
        .to_owned();
    Ok(PrivateSources {
        app_id: app_id.to_owned(),
        private_key: private_key.to_owned(),
        environment: environment.map(str::to_owned),
        signing_public_key,
        owner,
        repositories: repositories.into_iter().map(str::to_owned).collect(),
        runner,
        hold: raw.hold,
    })
}

fn context_name<'a>(value: &'a str, context: &str) -> Option<&'a str> {
    value
        .strip_prefix(context)
        .and_then(|rest| rest.strip_prefix('.'))
        .filter(|name| {
            !name.to_ascii_uppercase().starts_with("GITHUB_")
                && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                && name.chars().next().is_some_and(|c| !c.is_ascii_digit())
        })
}

fn environment_name(text: &str) -> Option<&str> {
    (!text.is_empty()
        && text.len() <= 255
        && !text.eq_ignore_ascii_case("images")
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')))
    .then_some(text)
}

fn public_key(text: &str) -> Option<String> {
    (text.len() == 64 && text.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| text.to_ascii_lowercase())
}

fn slug(text: &str) -> bool {
    !text.is_empty()
        && !text.starts_with('.')
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(environment: &str) -> RawPrivateSources {
        RawPrivateSources {
            app_id: "vars.APP_ID".to_owned(),
            private_key: "secrets.APP_KEY".to_owned(),
            environment: Some(environment.to_owned()),
            signing_public_key: Some("a".repeat(64)),
            repositories: vec!["acme/private-repo".to_owned()],
            runner: None,
            hold: None,
        }
    }

    #[test]
    fn refuses_reserved_images_environment_case_insensitively() {
        assert!(private_sources(&raw("private-sources")).is_ok());
        for reserved in ["images", "Images", "IMAGES"] {
            assert_eq!(
                private_sources(&raw(reserved)),
                Err(Reason::InvalidValue {
                    key: "private_sources.environment",
                    value: reserved.to_owned(),
                })
            );
        }
    }
}
