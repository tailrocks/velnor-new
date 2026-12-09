// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::Path;

use proc_macro2::{Delimiter, TokenStream, TokenTree};

use crate::helper_gate_census::rust_files;

const BUILDERS: [&str; 4] = ["named", "config", "scoped", "via"];
const METHODS: [&str; 2] = ["scoped", "via"];
const REMOVED: &str = "at_least_tool_version";
const GATE: &str = "HelperGate";

#[derive(Debug, Clone, PartialEq, Eq)]
enum Tok {
    Ident(String),
    Punct(char),
    Open(char),
    Close,
}

fn flatten(stream: TokenStream, out: &mut Vec<Tok>) {
    for tree in stream {
        match tree {
            TokenTree::Ident(ident) => out.push(Tok::Ident(ident.to_string())),
            TokenTree::Punct(punct) => {
                out.push(Tok::Punct(punct.as_char()));
            }
            TokenTree::Literal(_) => {}
            TokenTree::Group(group) => {
                let open = match group.delimiter() {
                    Delimiter::Parenthesis => '(',
                    Delimiter::Brace => '{',
                    Delimiter::Bracket => '[',
                    Delimiter::None => ' ',
                };
                out.push(Tok::Open(open));
                flatten(group.stream(), out);
                out.push(Tok::Close);
            }
        }
    }
}

fn ident(tokens: &[Tok], at: usize) -> Option<&str> {
    match tokens.get(at) {
        Some(Tok::Ident(name)) => Some(name),
        _ => None,
    }
}

fn path_sep(tokens: &[Tok], at: usize) -> bool {
    tokens.get(at) == Some(&Tok::Punct(':')) && tokens.get(at + 1) == Some(&Tok::Punct(':'))
}

fn is_registry_file(path: &str) -> bool {
    matches!(
        path,
        "crates/velnor-model/src/helper_gates.rs" | "crates/velnor-model/src/helper_gate.rs"
    ) || path.starts_with("crates/velnor-model/src/key_gates/")
}

fn aliases(tokens: &[Tok]) -> Vec<String> {
    let mut found = Vec::new();
    for at in 0..tokens.len() {
        if ident(tokens, at) == Some(GATE) && ident(tokens, at + 1) == Some("as") {
            found.extend(ident(tokens, at + 2).map(str::to_owned));
        }
        if ident(tokens, at) == Some("type")
            && tokens.get(at + 2) == Some(&Tok::Punct('='))
            && ident(tokens, at + 3) == Some(GATE)
        {
            found.extend(ident(tokens, at + 1).map(str::to_owned));
        }
    }
    found
}

fn use_statements_name_a_builder(tokens: &[Tok]) -> Vec<String> {
    let mut hits = Vec::new();
    let mut at = 0;
    while at < tokens.len() {
        if ident(tokens, at) == Some("use") {
            let end = tokens[at..]
                .iter()
                .position(|token| *token == Tok::Punct(';'))
                .map_or(tokens.len(), |offset| at + offset);
            let span = &tokens[at..end];
            if let Some(gate) = (0..span.len()).find(|&index| ident(span, index) == Some(GATE)) {
                hits.extend(
                    (gate..span.len())
                        .filter_map(|index| ident(span, index))
                        .filter(|name| BUILDERS.contains(name))
                        .map(|name| format!("use {GATE}::{name}")),
                );
            }
            at = end;
        }
        at += 1;
    }
    hits
}

pub(crate) fn construction_census(path: &str, text: &str) -> Result<Vec<String>, String> {
    let stream: TokenStream = text.parse().map_err(|error| format!("{error}"))?;
    let mut tokens = Vec::new();
    flatten(stream, &mut tokens);
    let mut found: Vec<String> = Vec::new();
    for at in 0..tokens.len() {
        if ident(&tokens, at) == Some(REMOVED) {
            found.push(REMOVED.to_owned());
        }
    }
    if !is_registry_file(path) {
        let owners: Vec<String> = [GATE.to_owned(), "Self".to_owned()]
            .into_iter()
            .chain(aliases(&tokens))
            .collect();
        for at in 0..tokens.len() {
            let Some(owner) = ident(&tokens, at).filter(|name| owners.iter().any(|o| o == name))
            else {
                if tokens.get(at) == Some(&Tok::Punct('.'))
                    && let Some(method) = ident(&tokens, at + 1).filter(|m| METHODS.contains(m))
                    && tokens.get(at + 2) == Some(&Tok::Open('('))
                {
                    found.push(format!(".{method}("));
                }
                continue;
            };
            if path_sep(&tokens, at + 1)
                && let Some(builder) = ident(&tokens, at + 3).filter(|b| BUILDERS.contains(b))
            {
                found.push(format!("{owner}::{builder}"));
            }
        }
        found.extend(use_statements_name_a_builder(&tokens));
    }
    Ok(found.into_iter().map(|what| format!("{path}: {what}")).collect())
}

pub(crate) fn workspace_census(root: &Path) -> Result<Vec<String>, String> {
    let manifest = root.join("Cargo.toml");
    let text = fs::read_to_string(&manifest).map_err(|error| format!("{}: {error}", manifest.display()))?;
    let table: toml::Table = toml::from_str(&text).map_err(|error| format!("{}: {error}", manifest.display()))?;
    let members = table
        .get("workspace")
        .and_then(|workspace| workspace.get("members"))
        .and_then(toml::Value::as_array)
        .ok_or_else(|| format!("{}: no workspace members", manifest.display()))?;
    let mut hits = Vec::new();
    for member in members {
        let name = member.as_str().ok_or("a workspace member is not a string")?;
        if name.contains('*') {
            return Err(format!("workspace member {name} is a glob; list members explicitly"));
        }
        for file in rust_files(&root.join(name))? {
            let relative = file
                .strip_prefix(root)
                .map_err(|error| error.to_string())?
                .to_string_lossy()
                .replace('\\', "/");
            if relative.split('/').any(|part| part == "target") {
                continue;
            }
            let source = fs::read_to_string(&file).map_err(|error| format!("{relative}: {error}"))?;
            hits.extend(construction_census(&relative, &source).map_err(|error| format!("{relative}: {error}"))?);
        }
    }
    Ok(hits)
}
