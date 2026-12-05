// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use toml::{Table, Value};

const UNSUPPORTED: [&str; 4] = [
    "git_release_body",
    "git_release_name",
    "git_release_latest",
    "changelog_path",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseDraft {
    pub body: String,
    pub prerelease: bool,
}

pub fn release_draft(
    config: &str,
    package: &str,
    version: &str,
    changelog: impl FnOnce() -> Result<String, String>,
) -> Result<ReleaseDraft, String> {
    let table: Table = config
        .parse()
        .map_err(|error| format!("release-plz.toml is not readable: {error}"))?;
    let entries = [
        table.get("workspace"),
        table
            .get("package")
            .and_then(Value::as_array)
            .and_then(|all| {
                all.iter()
                    .find(|entry| entry.get("name").and_then(Value::as_str) == Some(package))
            }),
    ];
    let setting = |key: &str| {
        entries
            .iter()
            .rev()
            .flatten()
            .find_map(|entry| entry.get(key))
    };
    if let Some(key) = UNSUPPORTED.iter().find(|key| setting(key).is_some()) {
        return Err(format!(
            "release-plz.toml sets {key}, which only release-plz applies"
        ));
    }
    let prerelease = match setting("git_release_type").map(Value::as_str) {
        None | Some(Some("prod")) => false,
        Some(Some("pre")) => true,
        Some(Some("auto")) => version
            .split('+')
            .next()
            .is_some_and(|core| core.contains('-')),
        Some(_) => return Err("git_release_type is not prod, pre or auto".to_owned()),
    };
    let body = match setting("changelog_update").map(Value::as_bool) {
        None | Some(Some(true)) => section(&changelog()?, version)?,
        Some(Some(false)) => String::new(),
        Some(None) => return Err("changelog_update is not a boolean".to_owned()),
    };
    Ok(ReleaseDraft { body, prerelease })
}

fn titled(line: &str, version: &str) -> bool {
    let Some(title) = line.strip_prefix("## ") else {
        return false;
    };
    let title = title.strip_prefix('[').unwrap_or(title);
    let title = title.strip_prefix('v').unwrap_or(title);
    title.strip_prefix(version).is_some_and(|rest| {
        rest.chars()
            .next()
            .is_none_or(|next| matches!(next, ']' | ' ' | '('))
    })
}

fn section(changelog: &str, version: &str) -> Result<String, String> {
    let mut fenced = false;
    let mut inside = false;
    let mut found: Vec<Vec<&str>> = Vec::new();
    for line in changelog.lines() {
        if line.starts_with("```") || line.starts_with("~~~") {
            fenced = !fenced;
        }
        if !fenced && (line.starts_with("# ") || line.starts_with("## ")) {
            inside = titled(line, version);
            if inside {
                found.push(Vec::new());
            }
        } else if inside && let Some(lines) = found.last_mut() {
            lines.push(line);
        }
    }
    match found.as_slice() {
        [only] => Ok(only.join("\n").trim().to_owned()),
        [] => Err(format!("CHANGELOG.md has no section for {version}")),
        _ => Err(format!(
            "CHANGELOG.md has more than one section for {version}"
        )),
    }
}
