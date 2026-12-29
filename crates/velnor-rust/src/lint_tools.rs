// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{
    LintJob, LintKind, MisePlatform, RepoView, RunnerLabel, RustCiConfig, ToolPin, ToolPins,
    ToolRequest,
};

use crate::config::CONFIG_PATH;
use crate::error::{DetectError, Reason};
use crate::lint_error::LintFault;
use crate::lint_tasks::{self, Catalog};

pub(crate) const ARBITRE_KIND: &str = "arbitre";
pub(crate) const ARBITRE_KEY: &str = "github:jdx/arbitre";
pub(crate) const JACTIONLINT: &str = "jactionlint";
pub(crate) const SHELLCHECK: &str = "shellcheck";
pub(crate) const ALINT: &str = "alint";
pub(crate) const NODE: &str = "node";
pub(crate) const RUST: &str = "rust";

pub(crate) enum Lookup<'a> {
    Missing,
    One(&'a str),
    Many(Vec<&'a str>),
}

fn basename(key: &str) -> &str {
    key.rsplit(['/', ':']).next().unwrap_or(key)
}

pub(crate) fn lookup<'a>(tools: &'a ToolPins, name: &str) -> Lookup<'a> {
    if let Some((key, _)) = tools.tools.get_key_value(name) {
        return Lookup::One(key);
    }
    if name.contains(':') {
        return Lookup::Missing;
    }
    let mut keys: Vec<&str> = tools
        .tools
        .keys()
        .map(String::as_str)
        .filter(|key| basename(key) == name)
        .collect();
    match keys.len() {
        0 => Lookup::Missing,
        1 => Lookup::One(keys.remove(0)),
        _ => Lookup::Many(keys),
    }
}

fn version_applies(request: &ToolRequest, platform: Option<MisePlatform<'_>>) -> bool {
    platform.is_none_or(|platform| request.applies_on(platform))
}

pub(crate) fn applies(pin: &ToolPin, platform: Option<MisePlatform<'_>>) -> bool {
    pin.requested.is_empty()
        || pin
            .requested
            .iter()
            .any(|request| version_applies(request, platform))
}

pub(crate) fn usable<'a>(tools: &'a ToolPins, runner: &RunnerLabel, name: &str) -> Option<&'a str> {
    match lookup(tools, name) {
        Lookup::One(key) => tools
            .tools
            .get(key)
            .filter(|pin| applies(pin, MisePlatform::runner(runner.as_str())))
            .map(|_| key),
        _ => None,
    }
}

pub(crate) fn helper_gates(lint: &LintJob) -> bool {
    matches!(&lint.kind, LintKind::MiseTask { task, .. } if lint.id.as_str() == "lint-helper-gates" && task == "./scripts/run-helper-gates.ts")
}

fn numeric(version: &str) -> bool {
    version
        .trim_start_matches('v')
        .starts_with(|c: char| c.is_ascii_digit())
}

fn covers(locked: &str, requested: &str) -> bool {
    let locked = locked.trim_start_matches('v');
    let requested = requested.trim_start_matches('v');
    locked == requested
        || locked
            .strip_prefix(requested)
            .is_some_and(|rest| rest.starts_with(['.', '-', '+']))
}

fn stale_version<'a>(pin: &'a ToolPin, platform: Option<MisePlatform<'_>>) -> Option<&'a str> {
    pin.requested
        .iter()
        .filter(|request| numeric(&request.version) && version_applies(request, platform))
        .find(|request| {
            !pin.locked
                .iter()
                .any(|locked| covers(&locked.version, &request.version))
        })
        .map(|request| request.version.as_str())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Need {
    Required,
    Optional,
}

fn verify(
    tools: &ToolPins,
    platform: Option<MisePlatform<'_>>,
    name: &str,
    need: Need,
) -> Result<(), LintFault> {
    let key = match lookup(tools, name) {
        Lookup::Missing if need == Need::Required => {
            return Err(LintFault::ToolUnpinned(name.to_owned()));
        }
        Lookup::Missing => return Ok(()),
        Lookup::Many(keys) => {
            return Err(LintFault::ToolAmbiguous {
                tool: name.to_owned(),
                keys: keys.into_iter().map(str::to_owned).collect(),
            });
        }
        Lookup::One(key) => key,
    };
    let pin = &tools.tools[key];
    if !applies(pin, platform) {
        return match need {
            Need::Required => Err(LintFault::ToolFiltered {
                tool: name.to_owned(),
                platform: platform.map_or_default(MisePlatform::lock_key),
            }),
            Need::Optional => Ok(()),
        };
    }
    match tools
        .locked_file
        .then(|| stale_version(pin, platform))
        .flatten()
    {
        Some(version) => Err(LintFault::ToolLockStale {
            tool: name.to_owned(),
            version: version.to_owned(),
        }),
        None => Ok(()),
    }
}

fn runs_github_script(text: &str) -> bool {
    text.lines().any(|line| {
        let line = line.trim_start();
        let line = line.strip_prefix("- ").unwrap_or(line).trim_start();
        line.strip_prefix("uses:").is_some_and(|action| {
            action
                .trim()
                .trim_matches(['"', '\''])
                .starts_with("actions/github-script@")
        })
    })
}

fn uses_github_script(view: &RepoView) -> bool {
    view.files
        .iter()
        .filter(|(path, _)| path.as_str().starts_with(".github/workflows/"))
        .any(|(_, bytes)| runs_github_script(&String::from_utf8_lossy(bytes)))
}

fn check_workflow_linter(
    tools: &ToolPins,
    platform: Option<MisePlatform<'_>>,
    github_script: bool,
    linter: &str,
) -> Result<(), LintFault> {
    let check = |name: &str, need| verify(tools, platform, name, need);
    check(linter, Need::Required)?;
    check(SHELLCHECK, Need::Optional)?;
    if github_script {
        check(NODE, Need::Required).map_err(|fault| match fault {
            LintFault::ToolUnpinned(_) | LintFault::ToolFiltered { .. } => LintFault::NodeRequired,
            other => other,
        })
    } else {
        check(NODE, Need::Optional)
    }
}

fn check_job(
    job: &LintJob,
    github_script: bool,
    tools: &ToolPins,
    config: &RustCiConfig,
    catalog: &Catalog,
) -> Result<(), LintFault> {
    let platform = MisePlatform::runner(config.runner.as_str());
    let check = |name: &str, need| verify(tools, platform, name, need);
    match &job.kind {
        LintKind::Arbitre { .. } => {
            check_workflow_linter(tools, platform, github_script, ARBITRE_KEY)
        }
        LintKind::Jactionlint { .. } => {
            check_workflow_linter(tools, platform, github_script, JACTIONLINT)
        }
        LintKind::Alint { tools: named, .. } => {
            check(ALINT, Need::Required)?;
            for name in named {
                check(name, Need::Required)?;
            }
            Ok(())
        }
        LintKind::MiseTask { task, tools: named } => {
            for name in named {
                check(name, Need::Required)?;
            }
            lint_tasks::check::check(catalog, tools, task, named)
        }
        LintKind::GeneratedCheck { from_source } => check(
            RUST,
            if *from_source {
                Need::Required
            } else {
                Need::Optional
            },
        ),
        LintKind::SecretPatterns { .. } => Ok(()),
    }
}

pub(crate) fn check(
    view: &RepoView,
    config: &RustCiConfig,
    tools: &ToolPins,
) -> Result<(), DetectError> {
    let catalog = if config
        .lint
        .iter()
        .any(|job| matches!(job.kind, LintKind::MiseTask { .. }))
    {
        lint_tasks::catalog(view, tools)
            .map_err(|reason| DetectError::invalid(&CONFIG_PATH, reason))?
    } else {
        Catalog::default()
    };
    let github_script = uses_github_script(view)
        || config
            .private_sources
            .as_ref()
            .is_some_and(|sources| sources.handoff().is_some());
    config.lint.iter().try_for_each(|job| {
        check_job(job, github_script, tools, config, &catalog)
            .map_err(|fault| DetectError::invalid(&CONFIG_PATH, Reason::Lint(fault)))
    })
}
