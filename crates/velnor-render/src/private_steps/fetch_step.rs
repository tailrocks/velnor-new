// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{FetchedManifest, RepoPath};

use crate::expression_length::{MAX_EXPRESSION_CHARACTERS, joined_length};
use crate::gate::{ON_DEFAULT_BRANCH, gate_parts};
use crate::helper_steps::hex_path;
use crate::release_steps::shell_word;
use crate::rules::{MAX_RUN_CHARACTERS, RenderedStep, Value};

const FETCH_MANIFESTS: &str = "VELNOR_FETCH_MANIFESTS";

#[derive(Clone, Copy)]
pub(crate) enum Auth<'a> {
    Token(&'a str),
    Anonymous,
}

struct Entry<'a> {
    path: &'a str,
    when: Option<String>,
}

pub(super) fn selected(
    manifests: &[FetchedManifest],
    listed: bool,
    auth: Auth<'_>,
) -> RenderedStep {
    let entries = manifests
        .iter()
        .map(|manifest| Entry {
            path: manifest.path.as_str(),
            when: manifest.selected_by.as_ref().map(|gate| {
                format!(
                    "${{{{ {ON_DEFAULT_BRANCH} || ({}) }}}}",
                    gate_parts(gate, false).join(" && ")
                )
            }),
        })
        .collect::<Vec<_>>();
    step(&entries, listed, auth)
}

pub(super) fn one(manifest: &str, auth: Auth<'_>) -> RenderedStep {
    step(
        &[Entry {
            path: manifest,
            when: None,
        }],
        false,
        auth,
    )
}

pub(super) fn every(manifests: &[RepoPath], listed: bool, auth: Auth<'_>) -> RenderedStep {
    let entries = manifests
        .iter()
        .map(|manifest| Entry {
            path: manifest.as_str(),
            when: None,
        })
        .collect::<Vec<_>>();
    step(&entries, listed, auth)
}

fn step(entries: &[Entry<'_>], listed: bool, auth: Auth<'_>) -> RenderedStep {
    let command = match auth {
        Auth::Token(_) => "velnor-ci fetch",
        Auth::Anonymous => "velnor-ci fetch --anonymous",
    };
    let mut plain = true;
    let arguments = entries
        .iter()
        .map(|entry| {
            let word = shell_word(entry.path);
            plain &= word == entry.path;
            format!("--manifest-path {word}")
        })
        .collect::<Vec<_>>()
        .join(" ");
    let run = format!("{command} {arguments}");
    let too_long = crate::helper_integrity::INVOCATION_PREFIX.len() + run.len()
        - "velnor-ci ".len()
        > MAX_RUN_CHARACTERS;
    let conditional = entries.iter().any(|entry| entry.when.is_some());
    let (run, variable) = if listed && (too_long || conditional) {
        (
            format!("{command} --manifests-env {FETCH_MANIFESTS}"),
            Some((FETCH_MANIFESTS.to_owned(), pairs(entries))),
        )
    } else if too_long && plain {
        (
            format!("{command} ${FETCH_MANIFESTS}"),
            Some((FETCH_MANIFESTS.to_owned(), Value::Text(arguments))),
        )
    } else {
        (run, None)
    };
    let (name, env) = match auth {
        Auth::Token(token) => (
            "Fetch the dependencies, then drop the token",
            vec![
                (
                    "VELNOR_PRIVATE_TOKEN".to_owned(),
                    Value::Expr(format!("${{{{ steps.{token}.outputs.token }}}}")),
                ),
                (
                    "VELNOR_API_URL".to_owned(),
                    Value::Expr("${{ github.api_url }}".to_owned()),
                ),
                (
                    "VELNOR_SERVER_URL".to_owned(),
                    Value::Expr("${{ github.server_url }}".to_owned()),
                ),
            ],
        ),
        Auth::Anonymous => ("Fetch the dependencies offline", Vec::new()),
    };
    RenderedStep {
        name: name.to_owned(),
        env: variable.into_iter().chain(env).collect(),
        run: Some(run),
        ..RenderedStep::generated()
    }
}

fn pairs(entries: &[Entry<'_>]) -> Value {
    let list = |answer: &dyn Fn(&Entry<'_>) -> String| {
        let items: Vec<String> = entries
            .iter()
            .map(|entry| format!("[\"{}\",{}]", hex_path(entry.path), answer(entry)))
            .collect();
        format!("[{}]", items.join(","))
    };
    let text = list(&|entry| entry.when.clone().unwrap_or_else(|| "true".to_owned()));
    if entries.iter().all(|entry| entry.when.is_none())
        || joined_length(&text) > MAX_EXPRESSION_CHARACTERS
    {
        return Value::Text(list(&|_| "true".to_owned()));
    }
    Value::BoundedExpr {
        max_bytes: list(&|_| "false".to_owned()).len(),
        text,
    }
}
