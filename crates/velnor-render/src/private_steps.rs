// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{
    HandoffStep, PrivateSources, PrivateVerdict, RepoPath, RootSlug, Step, StepKind,
};

use crate::gate::{ON_DEFAULT_BRANCH, SAVING_EVENTS, sources_step};
use crate::release_steps::shell_word;
use crate::rules::{RenderedStep, Value};
use crate::steps::RUN;

pub(crate) const TOKEN_STEP: &str = velnor_model::HandoffStep::PRIVATE_TOKEN_ID;
pub(crate) const CHECK_STEP: &str = "private-check";
pub(crate) const PRIVACY_STEP: &str = "private_repo";
pub(crate) const PRIVATE_REPOSITORY: &str = "steps.private_repo.outputs.private == 'true'";
pub(crate) mod fetch_step;
pub(crate) mod release_asset_steps;

/// The condition for creating an App token: a merge queue entry that `check` allowed, or a run
/// that is not a fork pull request and not a bot's.
pub(crate) fn token_allowed(check: &str) -> String {
    format!(
        "(github.event_name == 'merge_group' && steps.{check}.outputs.allowed == 'true') || (github.event_name != 'merge_group' && {})",
        crate::private_handoff::trusted_run()
    )
}

pub(crate) fn render_many(kind: &StepKind) -> Vec<RenderedStep> {
    if let StepKind::PrivateFetch {
        manifests,
        filled,
        filled_private,
        listed,
        anonymous,
        rust_toolchain,
        ..
    } = kind
    {
        let mut steps = if *anonymous {
            vec![fetch_step::selected(
                manifests,
                *listed,
                fetch_step::Auth::Anonymous,
            )]
        } else {
            fetch_step::chosen(
                manifests,
                filled,
                &saving_run(*filled_private),
                *listed,
                fetch_step::Auth::Token(TOKEN_STEP),
            )
        };
        if let Some(toolchain) = rust_toolchain {
            for step in &mut steps {
                step.env.push((
                    "RUSTUP_TOOLCHAIN".to_owned(),
                    Value::Text(toolchain.clone()),
                ));
            }
        }
        return steps;
    }
    vec![render(kind)]
}

pub(crate) fn render(kind: &StepKind) -> RenderedStep {
    match kind {
        StepKind::RepositoryPrivacy => privacy(),
        StepKind::PrivateCheck => check(),
        StepKind::PrivateToken { sources, .. } => token(sources),
        StepKind::PrivateFetch { .. } => render_many(kind)
            .into_iter()
            .next()
            .unwrap_or_else(RenderedStep::generated),
        StepKind::Handoff(HandoffStep::Keygen) => crate::private_handoff::keygen(),
        StepKind::Handoff(HandoffStep::Key) => crate::private_handoff::key(),
        StepKind::Handoff(HandoffStep::Open {
            job_key,
            signing_public_key,
            assets,
        }) => crate::private_handoff::open(job_key.as_str(), signing_public_key, assets),
        StepKind::ReleaseAssets { assets, part } => {
            crate::private_steps::release_asset_steps::render(assets, part)
        }
        _ => RenderedStep::generated(),
    }
}

pub(crate) fn repository_conditions(step: &Step) -> Vec<String> {
    if !step.private_repo {
        return Vec::new();
    }
    let mut conditions = vec![PRIVATE_REPOSITORY.to_owned()];
    if matches!(step.kind, StepKind::CacheRestore(_)) {
        conditions.push(format!("({})", token_allowed(CHECK_STEP)));
    }
    conditions
}

/// `cache decide` trusts `VELNOR_REPOSITORY_PRIVATE` alone, and a step `env` overrides
/// `$GITHUB_ENV`, so the step always sets it itself: to the privacy step's answer, or to an
/// empty string that refuses every private source.
pub(crate) fn decide_env(step: &Step) -> Vec<(String, Value)> {
    let StepKind::CacheDecide {
        private,
        sources_restore,
        ..
    } = &step.kind
    else {
        return Vec::new();
    };
    let mut env = Vec::new();
    match private {
        PrivateVerdict::Unset => {}
        PrivateVerdict::Cleared => env.push((
            "VELNOR_REPOSITORY_PRIVATE".to_owned(),
            Value::Text(String::new()),
        )),
        PrivateVerdict::Checked => env.push((
            "VELNOR_REPOSITORY_PRIVATE".to_owned(),
            Value::Expr(format!("${{{{ steps.{PRIVACY_STEP}.outputs.private }}}}")),
        )),
    }
    if let Some(lane) = sources_restore {
        env.push((
            "VELNOR_SOURCES_RESTORED".to_owned(),
            Value::Expr(format!(
                "${{{{ steps.{}.outputs.cache-hit }}}}",
                sources_step(lane)
            )),
        ));
    }
    env
}

fn api_env() -> Vec<(String, Value)> {
    vec![
        (
            "GITHUB_TOKEN".to_owned(),
            Value::Expr("${{ github.token }}".to_owned()),
        ),
        (
            "VELNOR_API_URL".to_owned(),
            Value::Expr("${{ github.api_url }}".to_owned()),
        ),
    ]
}

fn privacy() -> RenderedStep {
    RenderedStep {
        id: Some(PRIVACY_STEP.to_owned()),
        name: "Check that the repository is private".to_owned(),
        env: api_env(),
        run: Some("velnor-ci cache private-repo".to_owned()),
        ..RenderedStep::generated()
    }
}

pub(crate) fn unless_hit(cached: &[RootSlug]) -> Vec<String> {
    if cached.is_empty() {
        return Vec::new();
    }
    let misses: Vec<String> = cached
        .iter()
        .map(|slug| format!("steps.{}.outputs.cache-hit != 'true'", sources_step(slug)))
        .collect();
    vec![format!("({})", misses.join(" || "))]
}

pub(crate) fn release_phase(sources: &PrivateSources, manifest: &str) -> Vec<RenderedStep> {
    let mut phase = vec![RenderedStep {
        condition: None,
        ..token(sources)
    }];
    phase.extend(crate::revoking::consume(
        fetch_step::one(manifest, fetch_step::Auth::Token(TOKEN_STEP)),
        TOKEN_STEP,
        None,
    ));
    phase
}

pub(crate) fn consume_fetch(fetch: RenderedStep) -> Vec<RenderedStep> {
    crate::revoking::consume(fetch, TOKEN_STEP, Some(fetch_step::WITHOUT_TOKEN))
}

pub(crate) fn anonymous_fetch(manifest: &str) -> RenderedStep {
    fetch_step::one(manifest, fetch_step::Auth::Anonymous)
}

pub(crate) fn install_rust_toolchain(toolchain: &str) -> RenderedStep {
    RenderedStep {
        name: "Install the Rust toolchain for anonymous fetch".to_owned(),
        run: Some(format!(
            "rustup toolchain install {} --profile minimal --no-self-update",
            shell_word(toolchain)
        )),
        ..RenderedStep::generated()
    }
}

pub(crate) fn queued_phase(sources: &PrivateSources, manifest: &str) -> [RenderedStep; 3] {
    [
        check(),
        token(sources),
        fetch_step::one(manifest, fetch_step::Auth::Token(TOKEN_STEP)),
    ]
}

pub(crate) fn check() -> RenderedStep {
    RenderedStep {
        id: Some(CHECK_STEP.to_owned()),
        name: "Check that the merge queue entry is not from a fork".to_owned(),
        condition: Some("${{ github.event_name == 'merge_group' }}".to_owned()),
        env: vec![
            (
                "GITHUB_TOKEN".to_owned(),
                Value::Expr("${{ github.token }}".to_owned()),
            ),
            (
                "VELNOR_API_URL".to_owned(),
                Value::Expr("${{ github.api_url }}".to_owned()),
            ),
            (
                "VELNOR_MERGE_GROUP_HEAD_REF".to_owned(),
                Value::Expr("${{ github.event.merge_group.head_ref }}".to_owned()),
            ),
        ],
        run: Some("velnor-ci private-token-allowed".to_owned()),
        ..RenderedStep::generated()
    }
}

pub(crate) fn token(sources: &PrivateSources) -> RenderedStep {
    let repositories: Vec<&str> = sources.repositories.iter().map(String::as_str).collect();
    RenderedStep {
        id: Some(TOKEN_STEP.to_owned()),
        name: "Create a read-only token for the private repositories".to_owned(),
        condition: Some(format!("${{{{ {} }}}}", token_allowed(CHECK_STEP))),
        ..app_token(sources, &sources.owner, &repositories)
    }
}

pub(crate) fn app_token(
    sources: &PrivateSources,
    owner: &str,
    repositories: &[&str],
) -> RenderedStep {
    let names: Vec<String> = repositories
        .iter()
        .map(|name| format!("--repository={}", shell_word(name)))
        .collect();
    RenderedStep {
        env: vec![
            (
                "VELNOR_APP_CLIENT_ID".to_owned(),
                Value::Expr(format!("${{{{ vars.{} }}}}", sources.app_id)),
            ),
            (
                "VELNOR_APP_PRIVATE_KEY".to_owned(),
                Value::Expr(format!("${{{{ secrets.{} }}}}", sources.private_key)),
            ),
            (
                "VELNOR_API_URL".to_owned(),
                Value::Expr("${{ github.api_url }}".to_owned()),
            ),
        ],
        run: Some(format!(
            "velnor-ci app-token --owner={} {}",
            shell_word(owner),
            names.join(" ")
        )),
        ..RenderedStep::generated()
    }
}

/// The advisory DB is public, so this step runs with no token and no private config
/// (the job environment carries neither); cargo-deny then reads it with `--offline`.
pub(crate) fn advisory_fetch(configs: &[Option<RepoPath>]) -> RenderedStep {
    let run = configs
        .iter()
        .map(|config| match config {
            Some(path) => format!(
                "{RUN} cargo-deny --config {} fetch db",
                shell_word(path.as_str())
            ),
            None => format!("{RUN} cargo-deny fetch db"),
        })
        .collect::<Vec<_>>()
        .join(" && ");
    RenderedStep {
        name: "Fetch the RustSec advisory database".to_owned(),
        run: Some(run),
        ..RenderedStep::generated()
    }
}

fn saving_run(private: bool) -> String {
    let saving = format!("{ON_DEFAULT_BRANCH} && {SAVING_EVENTS}");
    if private {
        format!("{saving} && {PRIVATE_REPOSITORY}")
    } else {
        saving
    }
}

pub(crate) fn token_fetch(
    manifests: &[velnor_model::FetchedManifest],
    filled: &[RepoPath],
    filled_private: bool,
    listed: bool,
) -> RenderedStep {
    render(&StepKind::PrivateFetch {
        manifests: manifests.to_vec(),
        cached: Vec::new(),
        filled: filled.to_vec(),
        filled_private,
        listed,
        anonymous: false,
        rust_toolchain: None,
    })
}
