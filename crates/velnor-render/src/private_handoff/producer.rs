// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{PrivateSources, ReleaseAsset, ReleaseAssetPart};

use super::{RECIPIENTS, SIGNING_SECRET, api_env, recipients};
use crate::gate::{ON_DEFAULT_BRANCH, SAVING_EVENTS};
use crate::pinned_actions::GITHUB_SCRIPT;
use crate::private_steps::release_asset_steps;
use crate::private_steps::{CHECK_STEP, TOKEN_STEP, token, token_allowed};
use crate::rules::{RenderedStep, Value};

#[derive(Clone)]
pub(crate) enum Name {
    Plain(String),
    Expression(String),
}

#[derive(Clone)]
pub(crate) struct Candidate {
    pub key: String,
    pub name: Name,
    pub timeout_minutes: u16,
    pub selected: Vec<String>,
    pub fetches: Vec<RenderedStep>,
    pub cached: bool,
    pub assets: bool,
}

pub(crate) fn any_selected(candidates: &[Candidate]) -> Option<String> {
    if candidates
        .iter()
        .any(|candidate| candidate.selected.is_empty())
    {
        return None;
    }
    let groups: Vec<String> = candidates
        .iter()
        .map(|candidate| format!("({})", candidate.selected.join(" && ")))
        .collect();
    Some(format!("({})", groups.join(" || ")))
}

pub(crate) fn timeout_minutes(candidates: &[Candidate]) -> u16 {
    candidates
        .iter()
        .map(|candidate| candidate.timeout_minutes)
        .max()
        .map_or(0, |longest| {
            longest.saturating_add(super::recipients::KEY_WAIT_MINUTES)
        })
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Guards {
    pub(crate) checked: bool,
    pub(crate) saves: bool,
}

pub(crate) fn steps(
    sources: &PrivateSources,
    assets: &[ReleaseAsset],
    candidates: &[Candidate],
    restore: Option<&str>,
    guards: Guards,
) -> Vec<RenderedStep> {
    let recipients = recipients::value(candidates, assets.len());
    let mut steps = vec![budget(&recipients)];
    steps.extend(asset_phase(sources, assets, guards.saves));
    for candidate in candidates {
        steps.extend(candidate_steps(sources, candidate, restore, guards.checked));
    }
    steps.push(runtime_env());
    steps.push(seal(&recipients, assets));
    steps
}

fn asset_phase(
    sources: &PrivateSources,
    assets: &[ReleaseAsset],
    saves: bool,
) -> Vec<RenderedStep> {
    if assets.is_empty() {
        return Vec::new();
    }
    let count = assets.len();
    (0..count)
        .map(ReleaseAssetPart::Restore)
        .chain([
            ReleaseAssetPart::Check,
            ReleaseAssetPart::Token(sources.clone()),
            ReleaseAssetPart::Fetch,
        ])
        .chain((0..if saves { count } else { 0 }).map(ReleaseAssetPart::Save))
        .flat_map(|part| {
            let step = release_asset_steps::render(assets, &part);
            let save_index = match &part {
                ReleaseAssetPart::Save(index) => Some(*index),
                _ => None,
            };
            let extra = match part {
                ReleaseAssetPart::Fetch => format!("({})", release_asset_steps::held(assets)),
                ReleaseAssetPart::Save(_) => format!("({ON_DEFAULT_BRANCH} && {SAVING_EVENTS})"),
                _ => return vec![step],
            };
            let mut parts: Vec<String> = step
                .condition
                .iter()
                .map(|own| format!("({})", bare(own)))
                .collect();
            parts.push(extra);
            let mut rendered = vec![RenderedStep {
                condition: condition(&parts),
                ..step
            }];
            if let Some(index) = save_index {
                crate::private_steps::recheck::guard_private_cache_save(
                    &mut rendered,
                    format!("private_asset_producer_recheck_{index}"),
                    true,
                );
            }
            rendered
        })
        .collect()
}

fn condition(parts: &[String]) -> Option<String> {
    (!parts.is_empty()).then(|| format!("${{{{ {} }}}}", parts.join(" && ")))
}

fn bare(condition: &str) -> &str {
    condition
        .strip_prefix("${{ ")
        .and_then(|rest| rest.strip_suffix(" }}"))
        .unwrap_or(condition)
}

fn candidate_steps(
    sources: &PrivateSources,
    candidate: &Candidate,
    restore: Option<&str>,
    checked: bool,
) -> Vec<RenderedStep> {
    let token_id = format!("{TOKEN_STEP}-{}", candidate.key);
    let held = format!("steps.{token_id}.outputs.token != ''");
    let unless: Vec<String> = restore
        .filter(|_| candidate.cached)
        .map(|id| format!("(steps.{id}.outputs.cache-hit != 'true')"))
        .into_iter()
        .collect();
    let stage = RenderedStep {
        name: format!("Stage the sources of {}", candidate.key),
        condition: condition(&candidate.selected),
        run: Some(format!(
            "velnor-ci sources stage --job-key {}{}",
            candidate.key,
            if candidate.cached { "" } else { " --empty" }
        )),
        ..RenderedStep::default()
    };
    let mut token_parts = candidate.selected.clone();
    token_parts.extend(checked.then(|| format!("({})", token_allowed(CHECK_STEP))));
    token_parts.extend(unless.clone());
    let token = RenderedStep {
        id: Some(token_id.clone()),
        condition: condition(&token_parts),
        ..token(sources)
    };
    let stages = candidate.cached || !candidate.fetches.is_empty();
    let mut steps = Vec::new();
    if !candidate.fetches.is_empty() {
        steps.push(token);
    }
    steps.extend(stages.then_some(stage));
    steps.extend(candidate.fetches.iter().map(|fetch| {
        let mut parts = candidate.selected.clone();
        parts.extend(
            fetch
                .condition
                .as_deref()
                .map(|own| format!("({})", bare(own))),
        );
        parts.push(held.clone());
        redirected(fetch, &token_id, &candidate.key, condition(&parts))
    }));
    steps
}

pub(crate) fn tokened(fetch: &RenderedStep) -> RenderedStep {
    let mut env = fetch.env.clone();
    env.extend([
        (
            "VELNOR_PRIVATE_TOKEN".to_owned(),
            Value::Expr(format!("${{{{ steps.{TOKEN_STEP}.outputs.token }}}}")),
        ),
        (
            "VELNOR_API_URL".to_owned(),
            Value::Expr("${{ github.api_url }}".to_owned()),
        ),
        (
            "VELNOR_SERVER_URL".to_owned(),
            Value::Expr("${{ github.server_url }}".to_owned()),
        ),
    ]);
    RenderedStep {
        name: "Fetch the dependencies, then drop the token".to_owned(),
        env,
        run: fetch
            .run
            .as_ref()
            .map(|run| run.replacen("velnor-ci fetch --anonymous", "velnor-ci fetch", 1)),
        ..fetch.clone()
    }
}

fn redirected(
    fetch: &RenderedStep,
    token_id: &str,
    key: &str,
    condition: Option<String>,
) -> RenderedStep {
    let mut env: Vec<(String, Value)> = fetch
        .env
        .iter()
        .map(|(name, value)| match (name.as_str(), value) {
            ("VELNOR_PRIVATE_TOKEN", _) => (
                name.clone(),
                Value::Expr(format!("${{{{ steps.{token_id}.outputs.token }}}}")),
            ),
            _ => (name.clone(), value.clone()),
        })
        .collect();
    env.push((
        "CARGO_HOME".to_owned(),
        Value::Expr(format!("${{{{ runner.temp }}}}/velnor-sources/{key}")),
    ));
    RenderedStep {
        condition,
        env,
        ..fetch.clone()
    }
}

fn budget(recipients: &Value) -> RenderedStep {
    let mut env = api_env();
    env.push((RECIPIENTS.to_owned(), recipients.clone()));
    RenderedStep {
        name: "Check the request budget of the hand-off".to_owned(),
        env,
        run: Some(format!(
            "velnor-ci sources budget --recipients-env {RECIPIENTS}"
        )),
        ..RenderedStep::default()
    }
}

const EXPORT_RUNTIME_SCRIPT: &str = "core.exportVariable('ACTIONS_RESULTS_URL', process.env.ACTIONS_RESULTS_URL);\ncore.exportVariable('ACTIONS_RUNTIME_TOKEN', process.env.ACTIONS_RUNTIME_TOKEN);\n";

fn runtime_env() -> RenderedStep {
    RenderedStep {
        condition: Some("${{ !cancelled() }}".to_owned()),
        with: vec![(
            "script".to_owned(),
            Value::Text(EXPORT_RUNTIME_SCRIPT.to_owned()),
        )],
        ..GITHUB_SCRIPT.step("Give the seal step the artifact service".to_owned())
    }
}

fn seal(recipients: &Value, assets: &[ReleaseAsset]) -> RenderedStep {
    let assets = super::asset_arguments(assets);
    let mut env = api_env();
    env.extend([
        (
            "VELNOR_SOURCES_SIGNING_KEY".to_owned(),
            Value::Expr(format!("${{{{ {SIGNING_SECRET} }}}}")),
        ),
        (RECIPIENTS.to_owned(), recipients.clone()),
    ]);
    RenderedStep {
        name: "Seal the private sources to each job".to_owned(),
        condition: Some("${{ !cancelled() }}".to_owned()),
        env,
        run: Some(format!(
            "velnor-ci sources seal --into \"$RUNNER_TEMP/velnor-handoff\" --recipients-env {RECIPIENTS}{assets}"
        )),
        ..RenderedStep::default()
    }
}

#[cfg(test)]
mod tests {
    use velnor_model::{PrivateSources, ReleaseAsset};

    use super::{Candidate, Guards, Name, steps};

    #[test]
    fn asset_only_recipient_keeps_asset_steps_without_a_source_token() {
        let sources = PrivateSources {
            app_id: "app".to_owned(),
            private_key: "key".to_owned(),
            environment: Some("private".to_owned()),
            signing_public_key: Some("public".to_owned()),
            owner: "acme".to_owned(),
            repositories: vec!["private".to_owned()],
            runner: None,
        };
        let assets = [ReleaseAsset {
            owner: "acme".to_owned(),
            repo: "private".to_owned(),
            tag: "v1".to_owned(),
            name: "archive.tar".to_owned(),
            sha256: "a".repeat(64),
            dest: "target".to_owned(),
        }];
        let candidates = [Candidate {
            key: "asset-only".to_owned(),
            name: Name::Plain("Asset only".to_owned()),
            timeout_minutes: 5,
            selected: vec!["always()".to_owned()],
            fetches: Vec::new(),
            cached: false,
            assets: true,
        }];

        let rendered = steps(
            &sources,
            &assets,
            &candidates,
            None,
            Guards {
                checked: false,
                saves: true,
            },
        );

        assert!(
            !rendered
                .iter()
                .any(|step| step.id.as_deref() == Some("private-token-asset-only"))
        );
        assert!(
            rendered
                .iter()
                .any(|step| step.id.as_deref() == Some("release-asset-0"))
        );
        assert!(
            rendered
                .iter()
                .any(|step| step.id.as_deref() == Some("release-assets-token"))
        );
        assert!(rendered.iter().any(|step| {
            step.run
                .as_deref()
                .is_some_and(|run| run.starts_with("velnor-ci fetch-assets "))
        }));
        assert!(
            rendered.iter().any(|step| {
                step.name.as_str() == "Save the verified release asset archive.tar"
            })
        );
    }

    #[test]
    fn producer_asset_rechecks_fail_closed_when_visibility_is_unavailable() {
        let sources = PrivateSources {
            app_id: "app".to_owned(),
            private_key: "key".to_owned(),
            environment: Some("private".to_owned()),
            signing_public_key: Some("public".to_owned()),
            owner: "acme".to_owned(),
            repositories: vec!["private".to_owned()],
            runner: None,
        };
        let assets = [ReleaseAsset {
            owner: "acme".to_owned(),
            repo: "private".to_owned(),
            tag: "v1".to_owned(),
            name: "archive.tar".to_owned(),
            sha256: "a".repeat(64),
            dest: "target".to_owned(),
        }];
        let rendered = steps(
            &sources,
            &assets,
            &[],
            None,
            Guards {
                checked: false,
                saves: true,
            },
        );
        let recheck = rendered
            .iter()
            .find(|step| step.id.as_deref() == Some("private_asset_producer_recheck_0"))
            .expect("producer recheck exists");
        assert_eq!(
            recheck.run.as_deref(),
            Some("velnor-ci cache private-recheck --fail-unavailable")
        );
        let save = rendered
            .iter()
            .find(|step| step.name == "Save the verified release asset archive.tar")
            .expect("producer save exists");
        assert!(
            save.condition
                .as_deref()
                .is_some_and(|condition| condition.contains("outputs.not_public == 'true'"))
        );
    }
}
