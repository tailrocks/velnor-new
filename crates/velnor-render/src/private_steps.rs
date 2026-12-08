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

pub(crate) fn render(kind: &StepKind) -> RenderedStep {
    match kind {
        StepKind::RepositoryPrivacy => privacy(),
        StepKind::PrivateCheck => check(),
        StepKind::PrivateToken { sources, .. } => token(sources),
        StepKind::PrivateFetch {
            manifests,
            filled,
            filled_private,
            listed,
            anonymous,
            rust_toolchain,
            ..
        } => {
            let mut rendered = fetch_step::selected(
                manifests,
                *listed,
                if *anonymous {
                    fetch_step::Auth::Anonymous
                } else {
                    fetch_step::Auth::Token(TOKEN_STEP)
                },
            );
            if let Some(toolchain) = rust_toolchain {
                rendered.env.push((
                    "RUSTUP_TOOLCHAIN".to_owned(),
                    Value::Text(toolchain.clone()),
                ));
            }
            RenderedStep {
                condition: (!filled.is_empty() && !anonymous)
                    .then(|| format!("${{{{ !({}) }}}}", saving_run(*filled_private))),
                ..rendered
            }
        }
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
        _ => RenderedStep::default(),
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

pub(crate) fn guard_private_cache_save(
    steps: &mut Vec<RenderedStep>,
    id: String,
    fail_unavailable: bool,
) {
    let Some(index) = steps
        .iter()
        .position(|step| step.uses.as_deref() == Some(crate::steps::CACHE_SAVE))
    else {
        return;
    };
    let Some(save) = steps.get_mut(index) else {
        return;
    };
    let condition = save.condition.clone();
    save.condition = crate::gate::all_conditions(
        save.condition.take(),
        Some(format!(
            "${{{{ steps.{id}.outputs.not_public == 'true' }}}}"
        )),
    );
    let save_condition = save.condition.clone();
    if let Some(record) = steps
        .iter_mut()
        .find(|step| step.name.starts_with("Record the ") && step.name.ends_with(" cache key"))
    {
        record.condition = save_condition;
    }
    let suffix = if fail_unavailable {
        " --fail-unavailable"
    } else {
        ""
    };
    steps.insert(
        index,
        RenderedStep {
            id: Some(id),
            name: "Recheck that the repository is not anonymously visible before saving the cache"
                .to_owned(),
            condition,
            env: vec![(
                "VELNOR_API_URL".to_owned(),
                Value::Expr("${{ github.api_url }}".to_owned()),
            )],
            run: Some(format!("velnor-ci cache private-recheck{suffix}")),
            ..RenderedStep::default()
        },
    );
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
        ..RenderedStep::default()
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

pub(crate) fn release_phase(sources: &PrivateSources, manifest: &str) -> [RenderedStep; 2] {
    [
        RenderedStep {
            condition: None,
            ..token(sources)
        },
        fetch_step::one(manifest, fetch_step::Auth::Token(TOKEN_STEP)),
    ]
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
        ..RenderedStep::default()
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
        ..RenderedStep::default()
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
        ..RenderedStep::default()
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
        ..RenderedStep::default()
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

pub(crate) fn token_fetches(
    manifests: &[velnor_model::FetchedManifest],
    filled: &[RepoPath],
    filled_private: bool,
    listed: bool,
) -> Vec<RenderedStep> {
    let main = render(&StepKind::PrivateFetch {
        manifests: manifests.to_vec(),
        cached: Vec::new(),
        filled: filled.to_vec(),
        filled_private,
        listed,
        anonymous: false,
        rust_toolchain: None,
    });
    std::iter::once(main)
        .chain(filled_fetch(filled, filled_private, listed))
        .collect()
}

pub(crate) fn filled_fetch(filled: &[RepoPath], private: bool, listed: bool) -> Vec<RenderedStep> {
    if filled.is_empty() {
        return Vec::new();
    }
    vec![RenderedStep {
        name: "Fetch the dependencies of every root, then drop the token".to_owned(),
        condition: Some(format!("${{{{ {} }}}}", saving_run(private))),
        ..fetch_step::every(filled, listed, fetch_step::Auth::Token(TOKEN_STEP))
    }]
}

#[cfg(test)]
mod tests {
    use super::guard_private_cache_save;
    use crate::rules::RenderedStep;

    #[test]
    fn saved_key_recording_requires_the_visibility_recheck() {
        let mut steps = vec![
            RenderedStep {
                uses: Some(crate::steps::CACHE_SAVE.to_owned()),
                condition: Some("github.ref == 'refs/heads/main'".to_owned()),
                ..RenderedStep::default()
            },
            RenderedStep {
                id: Some("target_key".to_owned()),
                name: "Record the target cache key".to_owned(),
                condition: Some("github.ref == 'refs/heads/main'".to_owned()),
                ..RenderedStep::default()
            },
        ];

        guard_private_cache_save(&mut steps, "private_recheck".to_owned(), false);

        let expected = Some(
            "${{ (github.ref == 'refs/heads/main') && (steps.private_recheck.outputs.not_public == 'true') }}"
                .to_owned(),
        );
        assert_eq!(steps[1].condition, expected);
        assert_eq!(steps[2].condition, expected);
    }
}
