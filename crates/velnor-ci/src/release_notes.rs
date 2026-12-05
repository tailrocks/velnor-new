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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Underivable {
    pub reason: String,
    pub prerelease: bool,
}

impl From<String> for Underivable {
    fn from(reason: String) -> Self {
        Self {
            reason,
            prerelease: false,
        }
    }
}

fn entries<'a>(table: &'a Table, package: &str) -> [Option<&'a Value>; 2] {
    [
        table.get("workspace"),
        table
            .get("package")
            .and_then(Value::as_array)
            .and_then(|all| {
                all.iter()
                    .find(|entry| entry.get("name").and_then(Value::as_str) == Some(package))
            }),
    ]
}

fn setting<'a>(entries: &[Option<&'a Value>; 2], key: &str) -> Option<&'a Value> {
    entries
        .iter()
        .rev()
        .flatten()
        .find_map(|entry| entry.get(key))
}

#[must_use]
pub fn releases(config: &str, package: &str) -> bool {
    config.parse::<Table>().is_ok_and(|table| {
        setting(&entries(&table, package), "git_release_enable").and_then(Value::as_bool)
            != Some(false)
    })
}

pub fn release_draft(
    config: &str,
    package: &str,
    version: &str,
    changelog: impl FnOnce() -> Result<String, String>,
) -> Result<ReleaseDraft, Underivable> {
    let table: Table = config
        .parse()
        .map_err(|error| format!("release-plz.toml is not readable: {error}"))?;
    let entries = entries(&table, package);
    let prerelease = match setting(&entries, "git_release_type").map(Value::as_str) {
        None | Some(Some("prod")) => Ok(false),
        Some(Some("pre")) => Ok(true),
        Some(Some("auto")) => Ok(version
            .split('+')
            .next()
            .is_some_and(|core| core.contains('-'))),
        Some(_) => Err("git_release_type is not prod, pre or auto".to_owned()),
    };
    let fail = |reason: String| Underivable {
        reason,
        prerelease: prerelease == Ok(true),
    };
    if let Some(key) = UNSUPPORTED
        .iter()
        .find(|key| setting(&entries, key).is_some())
    {
        return Err(fail(format!(
            "release-plz.toml sets {key}, which only release-plz applies"
        )));
    }
    let prerelease = prerelease.clone().map_err(fail)?;
    let body = match setting(&entries, "changelog_update").map(Value::as_bool) {
        None | Some(Some(true)) => changelog().and_then(|text| section(&text, version)),
        Some(Some(false)) => Ok(String::new()),
        Some(None) => Err("changelog_update is not a boolean".to_owned()),
    }
    .map_err(fail)?;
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

fn fence(line: &str) -> Option<(char, usize, &str)> {
    let rest = line.trim_start_matches(' ');
    let mark = rest.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let run = rest.chars().take_while(|c| *c == mark).count();
    (line.len() - rest.len() < 4 && run >= 3).then(|| (mark, run, &rest[run..]))
}

fn section(changelog: &str, version: &str) -> Result<String, String> {
    let mut open: Option<(char, usize)> = None;
    let mut inside = false;
    let mut found: Vec<Vec<&str>> = Vec::new();
    for line in changelog.lines() {
        match (fence(line), open) {
            (Some((mark, run, tail)), Some((was, length)))
                if mark == was && run >= length && tail.trim().is_empty() =>
            {
                open = None;
            }
            (Some((mark, run, _)), None) => open = Some((mark, run)),
            _ => {}
        }
        if open.is_none() && (line.starts_with("# ") || line.starts_with("## ")) {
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
