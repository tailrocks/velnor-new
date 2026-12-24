// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;

use serde::Deserialize;
use velnor_model::{
    JobId, LintJob, LintKind, LintPlacement, PathGlob, RepoPath, RepoView, RustCiConfig, ToolPins,
};

use crate::config::rule_glob;
use crate::error::{DetectError, Reason};
use crate::lint_tools::{ALINT, ARBITRE, JACTIONLINT};
use crate::mise::tool_pins;

const MISE_TASK: &str = "mise-task";
const GENERATED_CHECK: &str = "generated-check";
const SECRET_PATTERNS: &str = "secret-patterns";
const PREFIX: &str = "lint-";
const DEFAULT_TIMEOUT_MINUTES: u16 = 10;
const TIMEOUT_RANGE: std::ops::RangeInclusive<u16> = 1..=360;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawLint {
    kind: String,
    id: Option<String>,
    name: Option<String>,
    timeout_minutes: Option<u16>,
    config: Option<String>,
    probe: Option<String>,
    task: Option<String>,
    tools: Option<Vec<String>>,
    inputs: Option<Vec<String>>,
    from_source: Option<bool>,
    gate_on_plan: Option<bool>,
    job: Option<String>,
    allow: Option<Vec<String>>,
}

fn word(value: &str) -> bool {
    !value.is_empty()
        && !value.starts_with('-')
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_-./:@".contains(c))
}

fn path(key: &'static str, value: Option<String>) -> Result<Option<RepoPath>, Reason> {
    value
        .map(|text| {
            let invalid = |value| Reason::InvalidValue { key, value };
            if !word(&text) {
                return Err(invalid(text));
            }
            RepoPath::new(text.clone()).map_err(|_| invalid(text))
        })
        .transpose()
}

fn tool_names(tools: Option<Vec<String>>) -> Result<Vec<String>, Reason> {
    let tools = tools.unwrap_or_default();
    match tools.iter().find(|tool| !word(tool)) {
        Some(tool) => Err(Reason::InvalidValue {
            key: "lint.tools",
            value: tool.clone(),
        }),
        None => Ok(tools),
    }
}

fn foreign(kind: &str, key: &'static str, present: bool) -> Result<(), Reason> {
    if present {
        Err(Reason::LintKeyForeign {
            kind: kind.to_owned(),
            key,
        })
    } else {
        Ok(())
    }
}

fn identifier(raw_id: Option<String>, fallback: &str) -> Result<JobId, Reason> {
    let tail = raw_id.unwrap_or_else(|| {
        fallback
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' {
                    c
                } else {
                    '-'
                }
            })
            .collect()
    });
    JobId::new(format!("{PREFIX}{tail}")).map_err(|_| Reason::InvalidValue {
        key: "lint.id",
        value: tail,
    })
}

fn title(raw_name: Option<String>, fallback: String) -> Result<String, Reason> {
    let name = raw_name.unwrap_or(fallback);
    if name.trim().is_empty() || name.contains("${{") || name.chars().any(char::is_control) {
        return Err(Reason::InvalidValue {
            key: "lint.name",
            value: name,
        });
    }
    Ok(name)
}

fn inputs(raw: Option<Vec<String>>) -> Result<Vec<PathGlob>, Reason> {
    let Some(entries) = raw else {
        return Ok(Vec::new());
    };
    if entries.is_empty() {
        return Err(Reason::InvalidValue {
            key: "lint.inputs",
            value: "[]".to_owned(),
        });
    }
    entries
        .into_iter()
        .map(|entry| {
            if entry.contains(['?', '[', ']']) {
                return Err(Reason::UnsupportedGlob {
                    key: "lint.inputs",
                    value: entry,
                });
            }
            rule_glob("lint.inputs", entry)
        })
        .collect()
}

fn placement(raw: Option<&str>) -> Result<LintPlacement, Reason> {
    match raw {
        None => Ok(LintPlacement::Lane),
        Some("own") => Ok(LintPlacement::Own),
        Some(other) => Err(Reason::InvalidValue {
            key: "lint.job",
            value: other.to_owned(),
        }),
    }
}

fn allowed(raw: Option<Vec<String>>) -> Result<Vec<RepoPath>, Reason> {
    let mut paths = Vec::new();
    for entry in raw.unwrap_or_default() {
        let invalid = |value: String| Reason::InvalidValue {
            key: "lint.allow",
            value,
        };
        let text = entry.trim_end_matches('/');
        if !word(text) || text == "." || text.split('/').any(|part| part.is_empty() || part == "..")
        {
            return Err(invalid(entry));
        }
        let path = RepoPath::new(text.to_owned()).map_err(|_| invalid(entry.clone()))?;
        if paths.contains(&path) {
            return Err(invalid(entry));
        }
        paths.push(path);
    }
    paths.sort();
    Ok(paths)
}

fn secret_patterns(
    raw: &RawLint,
    config: Option<&RepoPath>,
    probe: Option<&RepoPath>,
) -> Result<(LintKind, String, String), Reason> {
    let kind = SECRET_PATTERNS;
    foreign(kind, "inputs", raw.inputs.is_some())?;
    foreign(kind, "config", config.is_some())?;
    foreign(kind, "probe", probe.is_some())?;
    foreign(kind, "task", raw.task.is_some())?;
    foreign(kind, "tools", raw.tools.is_some())?;
    Ok((
        LintKind::SecretPatterns {
            allow: allowed(raw.allow.clone())?,
        },
        SECRET_PATTERNS.to_owned(),
        "Secret patterns".to_owned(),
    ))
}

fn lint(raw: RawLint) -> Result<LintJob, Reason> {
    let kind = raw.kind.as_str();
    if kind != SECRET_PATTERNS {
        foreign(kind, "allow", raw.allow.is_some())?;
    }
    if kind != GENERATED_CHECK {
        foreign(kind, "gate_on_plan", raw.gate_on_plan.is_some())?;
    }
    let config = path("lint.config", raw.config.clone())?;
    let probe = path("lint.probe", raw.probe.clone())?;
    if kind != GENERATED_CHECK {
        foreign(kind, "from_source", raw.from_source.is_some())?;
    }
    let (kind, id, name) = match kind {
        ARBITRE => {
            foreign(kind, "probe", probe.is_some())?;
            foreign(kind, "task", raw.task.is_some())?;
            foreign(kind, "tools", raw.tools.is_some())?;
            (
                LintKind::Arbitre { config },
                ARBITRE.to_owned(),
                "Arbitre".to_owned(),
            )
        }
        JACTIONLINT => {
            foreign(kind, "probe", probe.is_some())?;
            foreign(kind, "task", raw.task.is_some())?;
            foreign(kind, "tools", raw.tools.is_some())?;
            (
                LintKind::Jactionlint { config },
                JACTIONLINT.to_owned(),
                "Jactionlint".to_owned(),
            )
        }
        ALINT => {
            foreign(kind, "task", raw.task.is_some())?;
            let config = config.ok_or(Reason::MissingKey("lint.config"))?;
            let tools = tool_names(raw.tools.clone())?;
            (
                LintKind::Alint {
                    config,
                    probe,
                    tools,
                },
                ALINT.to_owned(),
                "Alint".to_owned(),
            )
        }
        MISE_TASK => {
            foreign(kind, "config", config.is_some())?;
            foreign(kind, "probe", probe.is_some())?;
            let task = raw.task.clone().ok_or(Reason::MissingKey("lint.task"))?;
            if !word(&task) {
                return Err(Reason::InvalidValue {
                    key: "lint.task",
                    value: task,
                });
            }
            let tools = tool_names(raw.tools.clone())?;
            let id = task.clone();
            let name = format!("Mise task {task}");
            (LintKind::MiseTask { task, tools }, id, name)
        }
        GENERATED_CHECK => {
            foreign(kind, "inputs", raw.inputs.is_some())?;
            foreign(kind, "config", config.is_some())?;
            foreign(kind, "probe", probe.is_some())?;
            foreign(kind, "task", raw.task.is_some())?;
            foreign(kind, "tools", raw.tools.is_some())?;
            (
                LintKind::GeneratedCheck {
                    from_source: raw.from_source.unwrap_or(false),
                },
                GENERATED_CHECK.to_owned(),
                "Generated workflows".to_owned(),
            )
        }
        SECRET_PATTERNS => secret_patterns(&raw, config.as_ref(), probe.as_ref())?,
        other => {
            return Err(Reason::InvalidValue {
                key: "lint.kind",
                value: other.to_owned(),
            });
        }
    };
    let timeout_minutes = raw.timeout_minutes.unwrap_or(DEFAULT_TIMEOUT_MINUTES);
    if !TIMEOUT_RANGE.contains(&timeout_minutes) {
        return Err(Reason::OutOfRange {
            key: "lint.timeout_minutes",
            value: timeout_minutes,
            min: *TIMEOUT_RANGE.start(),
            max: *TIMEOUT_RANGE.end(),
        });
    }
    Ok(LintJob {
        id: identifier(raw.id, &id)?,
        name: title(raw.name, name)?,
        timeout_minutes,
        inputs: inputs(raw.inputs)?,
        plan_gated: raw.gate_on_plan.unwrap_or(false),
        placement: placement(raw.job.as_deref())?,
        kind,
    })
}

pub(crate) fn parse(raw: Vec<RawLint>) -> Result<Vec<LintJob>, Reason> {
    let jobs = raw.into_iter().map(lint).collect::<Result<Vec<_>, _>>()?;
    let mut seen = BTreeSet::new();
    let mut slugs = BTreeSet::new();
    match jobs
        .iter()
        .find(|job| !seen.insert(job.id.clone()) || !slugs.insert(job.slug()))
    {
        Some(job) => Err(Reason::LintDuplicate(job.id.to_string())),
        None => Ok(jobs),
    }
}

pub(crate) fn pinned_tools(
    view: &RepoView,
    config: &RustCiConfig,
) -> Result<ToolPins, DetectError> {
    let tools = tool_pins(&view.files)?;
    crate::lint_tools::check(view, config, &tools)?;
    Ok(tools)
}
