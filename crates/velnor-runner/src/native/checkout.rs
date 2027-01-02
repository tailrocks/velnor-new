// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
// SPDX-FileContributor: tailrocks/velnor-legacy@1b9fc0388925d21ff44ba1be5027684c38c8e4c9 crates/velnor-runner/src/checkout.rs

mod inputs;
mod materialize;

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;

use self::inputs::Options;
use self::materialize::{
    Materialized, empty_directory, ensure_disjoint, hold, invalid, materialize, probe,
};
use super::checkout_pin::require_pinned_revision;
use super::depth::Depth;
use super::git::ask;
use crate::broker::{
    Lease, Request, StoreWriter, TREE_PROBE, TrustedFacts, mirror_path, odb, seed,
};
use crate::exec::{
    ActionId, BuiltinAction, DeclaredInputs, ExecError, InputValue, ProcessOutcome, StepContext,
    StepFuture, StepResult, UnknownInputs,
};
use crate::store::store_root;

pub(super) struct Checkout {
    pub(super) store: std::sync::Arc<StoreWriter>,
    pub(super) lease: Mutex<Option<Lease>>,
}

impl BuiltinAction for Checkout {
    fn id(&self) -> ActionId {
        ActionId::Checkout
    }

    fn handles(&self, reference: &str) -> bool {
        super::names_repository(reference, "actions/checkout")
    }

    fn problem(&self, reference: &str, inputs: &DeclaredInputs) -> Option<String> {
        if let Err(error) = require_pinned_revision(reference) {
            return Some(super::reason(error));
        }
        self.store.facts().err().or_else(|| match inputs {
            DeclaredInputs::Known(inputs) => Options::validate(inputs).err(),
            DeclaredInputs::Unknown(UnknownInputs::Whole) => Some(
                "actions/checkout cannot validate an expression-valued 'with:' in velnor-runner"
                    .to_owned(),
            ),
            DeclaredInputs::Unknown(UnknownInputs::Name) => Some(
                "actions/checkout cannot validate an expression-valued input name in 'with:' in velnor-runner"
                    .to_owned(),
            ),
        })
    }

    fn run<'a>(&'a self, ctx: &'a mut StepContext<'_>) -> StepFuture<'a> {
        Box::pin(async move {
            let result = checkout(&self.store, &self.lease, ctx).await?;
            Ok((result, None))
        })
    }
}

struct Target {
    sha: String,
    reference: String,
    ref_input: bool,
}

enum Outcome {
    Done { commit: String, reference: String },
    Ended(StepResult),
}

fn matches_fact_ref(fact: &str, requested: &str) -> bool {
    if requested == fact {
        return true;
    }
    fact.strip_prefix("refs/heads/")
        .is_some_and(|name| requested == name)
        || fact
            .strip_prefix("refs/tags/")
            .is_some_and(|name| requested == name)
}

async fn resolve_target(
    store: &StoreWriter,
    ctx: &mut StepContext<'_>,
    facts: &TrustedFacts,
    mirror: &Path,
    options: &Options,
) -> Result<Result<Target, StepResult>, ExecError> {
    let Some(requested) = &options.reference else {
        return Ok(Ok(Target {
            sha: facts.sha.as_str().to_owned(),
            reference: facts.git_ref(),
            ref_input: false,
        }));
    };
    if requested.len() == 40 && requested.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        let sha = requested.to_ascii_lowercase();
        let reference = odb::resolve_ref(mirror, requested)
            .map_or_else(|| requested.clone(), |(_, canonical)| canonical);
        return Ok(Ok(Target {
            sha,
            reference,
            ref_input: true,
        }));
    }
    let fact_ref = facts.git_ref();
    if matches_fact_ref(&fact_ref, requested) {
        return Ok(Ok(Target {
            sha: facts.sha.as_str().to_owned(),
            reference: fact_ref,
            ref_input: true,
        }));
    }
    match ask(store, ctx, |token| Request::FetchMirror {
        token,
        all_refs: true,
    })
    .await
    {
        Ok(()) => {}
        Err(ExecError::Cancelled) => return Ok(Err(StepResult::Cancelled)),
        Err(error) => return Err(error),
    }
    if let Some((sha, canonical)) = odb::resolve_ref(mirror, requested) {
        return Ok(Ok(Target {
            sha,
            reference: canonical,
            ref_input: true,
        }));
    }
    Err(ExecError::Invalid(format!(
        "checkout: the ref '{requested}' was not found"
    )))
}

async fn ensure_mirror_present(
    store: &StoreWriter,
    ctx: &mut StepContext<'_>,
    mirror: &Path,
    options: &Options,
    target: &Target,
) -> Result<Option<Outcome>, ExecError> {
    let tree = format!("{}^{{tree}}", target.sha);
    let args = [TREE_PROBE.as_slice(), &[tree.as_str()]].concat();
    let present = probe(ctx, mirror, &args).await?;
    if present == ProcessOutcome::Cancelled {
        return Ok(Some(Outcome::Ended(StepResult::Cancelled)));
    }
    let all_refs = options.depth == Depth::Full;
    if present == ProcessOutcome::Failed
        || all_refs
        || options.depth.fetches_through_the_mirror_refs()
    {
        let want_all = all_refs || (target.ref_input && present == ProcessOutcome::Failed);
        match ask(store, ctx, |token| Request::FetchMirror {
            token,
            all_refs: want_all,
        })
        .await
        {
            Ok(()) => {}
            Err(ExecError::Cancelled) => return Ok(Some(Outcome::Ended(StepResult::Cancelled))),
            Err(error) => return Err(error),
        }
    }
    Ok(None)
}

async fn materialize_or_repair(
    store: &StoreWriter,
    lease: &Mutex<Option<Lease>>,
    ctx: &mut StepContext<'_>,
    mirror: &Path,
    facts: &TrustedFacts,
    options: &Options,
    target: &Target,
) -> Result<Materialized, ExecError> {
    let all_refs = options.depth == Depth::Full;
    if let Some(ended) = empty_directory(ctx.workspace, ctx.cancel.as_ref())
        .await
        .map_err(invalid)?
    {
        return Ok(Materialized::Ended(ended));
    }
    let mut state = materialize(store, ctx, lease, mirror, facts, options, &target.sha).await?;
    if let Materialized::CheckoutFailed(failed) = state {
        hold(lease, None);
        ask(store, ctx, |token| Request::RepairMirror {
            token,
            window: options.depth.window(),
            failed,
            all_refs,
        })
        .await?;
        if let Some(ended) = empty_directory(ctx.workspace, ctx.cancel.as_ref())
            .await
            .map_err(invalid)?
        {
            return Ok(Materialized::Ended(ended));
        }
        state = materialize(store, ctx, lease, mirror, facts, options, &target.sha).await?;
    }
    Ok(state)
}

async fn populate(
    store: &StoreWriter,
    lease: &Mutex<Option<Lease>>,
    facts: &TrustedFacts,
    options: &Options,
    ctx: &mut StepContext<'_>,
) -> Result<Outcome, ExecError> {
    let mirror = mirror_path(&store_root(), facts).map_err(invalid)?;
    for guarded in [
        &store_root().join("git"),
        &store_root().join("git-seeds"),
        ctx.temp,
    ] {
        ensure_disjoint(ctx.workspace, guarded).map_err(invalid)?;
    }
    let target = match resolve_target(store, ctx, facts, &mirror, options).await? {
        Ok(target) => target,
        Err(ended) => return Ok(Outcome::Ended(ended)),
    };
    let key = seed::key(
        &target.sha,
        &options.depth_key(),
        &options.sparse,
        options.cone,
    );
    if options.seeds_allowed()
        && seed::try_clone(
            &store_root(),
            facts,
            &target.sha,
            &key,
            &options.sparse,
            options.cone,
            ctx.workspace,
        )
        .await
        .is_some()
    {
        return Ok(Outcome::Done {
            commit: target.sha,
            reference: target.reference,
        });
    }
    if let Some(outcome) = ensure_mirror_present(store, ctx, &mirror, options, &target).await? {
        return Ok(outcome);
    }
    match materialize_or_repair(store, lease, ctx, &mirror, facts, options, &target).await? {
        Materialized::Done => {
            if options.seeds_allowed()
                && let Err(error) = store
                    .publish_seed(
                        &target.sha,
                        &key,
                        &options.sparse,
                        options.cone,
                        ctx.workspace,
                    )
                    .await
            {
                ctx.log(&format!("checkout: {error}"));
            }
            Ok(Outcome::Done {
                commit: target.sha,
                reference: target.reference,
            })
        }
        Materialized::Ended(ended) => Ok(Outcome::Ended(ended)),
        Materialized::CheckoutFailed(_) => Err(ExecError::Invalid(
            "checkout: git checkout failed".to_owned(),
        )),
    }
}

async fn checkout(
    store: &StoreWriter,
    lease: &Mutex<Option<Lease>>,
    ctx: &mut StepContext<'_>,
) -> Result<StepResult, ExecError> {
    require_pinned_revision(&ctx.reference)?;
    let evaluated: BTreeMap<String, InputValue> = ctx
        .inputs
        .iter()
        .map(|(name, value)| (name.clone(), InputValue::Literal(value.clone())))
        .collect();
    Options::validate(&evaluated).map_err(ExecError::Unsupported)?;
    let options = Options::parse(&ctx.inputs)?;
    let facts = store.facts().map_err(ExecError::Invalid)?;
    match populate(store, lease, facts, &options, ctx).await? {
        Outcome::Done { commit, reference } => {
            ctx.set_output("commit", &commit);
            ctx.set_output("ref", &reference);
            Ok(StepResult::Succeeded)
        }
        Outcome::Ended(ended) => Ok(ended),
    }
}
