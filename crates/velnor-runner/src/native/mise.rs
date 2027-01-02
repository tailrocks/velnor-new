// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
// SPDX-FileContributor: tailrocks/velnor-legacy@1b9fc0388925d21ff44ba1be5027684c38c8e4c9 crates/velnor-runner/src/mise.rs

use std::collections::BTreeMap;
use std::sync::Arc;

use futures_util::FutureExt;
use uuid::Uuid;
use velnor_model::{MBX_TOOL, MisePlatform};

mod binary;
mod cargo_shim;
mod child;
mod executable_only;
mod export;
mod forward;
pub(crate) mod identity;
mod index;
mod inputs;
mod isolation;
mod key;
mod mounts;
mod paths;
mod pin;
mod readonly;
mod source;
mod store;
#[cfg(test)]
mod testing;
mod tools;
mod walk;
mod warm;

use self::binary::{Fetched, provision, verify_inputs};
use self::child::Mise;
use self::executable_only::{binary_only, require_runner_temp};
use self::export::{ActivationData, export};
use self::inputs::MiseInputs;
use self::isolation::Isolation;
use self::key::{ActivationDigest, ToolsKey, ToolsStoreKey};
use self::pin::require_pinned_revision;
use self::source::{Install, ToolsSource, select};
use self::store::{JobStore, create_shims, shims_dir, validate_shims};
use self::tools::resolve;
use super::mise_committed::{AcceptedConfig, read_key_files};
use super::mise_lock::{enforce_locked_mise_policy, require_sole_config};
use super::mise_mbx::CargoRoute;
use super::mise_policy::is_env_name;
use super::setup_velnor::SetupVelnor;
use crate::broker::{Request, Response, StoreWriter, TrustedFacts};
use crate::exec::{
    ActionId, AdapterRegistry, BuiltinAction, DeclaredInputs, ExecError, InputValue,
    ProcessOutcome, StepContext, StepFuture, StepResult, UnknownInputs,
};
use crate::job_path::PinnedTemp;
use crate::store::store_root;

const ACTION: &str = "jdx/mise-action";
const INSTALL_FAILED: &str = "mise install --locked failed; see the mise output above";
const HIGH_DECISION_ENV: [(&str, &str); 3] = [
    ("MISE_NO_CONFIG", "1"),
    ("MISE_NO_ENV", "1"),
    ("MISE_NO_HOOKS", "1"),
];

fn tool_variable(key: &str) -> String {
    let name = key.rsplit(':').next().unwrap_or(key);
    let mut out = String::from("VELNOR_TOOL_");
    for character in name.chars() {
        if character.is_ascii_alphanumeric() {
            out.push(character.to_ascii_uppercase());
        } else {
            out.push('_');
        }
    }
    out
}

pub(super) fn register(registry: &mut AdapterRegistry, store: &Arc<StoreWriter>) {
    registry.register(Box::new(MiseAction {
        facts: store.facts().cloned(),
        store: Arc::clone(store),
    }));
    registry.register(Box::new(SetupVelnor {
        store: Arc::clone(store),
    }));
}

fn env_command(name: &str, value: &str) -> Result<String, ExecError> {
    if !is_env_name(name) {
        return Err(ExecError::Invalid(format!(
            "mise env name '{}' cannot be exported to a later step",
            name.escape_debug()
        )));
    }
    let delimiter = format!("velnor_{}", Uuid::new_v4().simple());
    Ok(format!("{name}<<{delimiter}\n{value}\n{delimiter}\n"))
}

async fn install_into_job(
    ctx: &mut StepContext<'_>,
    mise: &Mise,
    inputs: &MiseInputs,
    route: CargoRoute,
) -> Result<Option<StepResult>, ExecError> {
    let mut args = vec!["install".to_owned(), "--locked".to_owned()];
    args.extend(inputs.install_args.split_whitespace().map(str::to_owned));
    let routed = route == CargoRoute::PinnedMbx;
    if routed && args.len() > 2 && !args.iter().any(|arg| arg == MBX_TOOL) {
        args.push(MBX_TOOL.to_owned());
    }
    mise.guard(ctx.cancel.as_ref()).await?;
    match mise.run(ctx, &args).await? {
        ProcessOutcome::Succeeded => Ok(None),
        ProcessOutcome::Cancelled => Ok(Some(StepResult::Cancelled)),
        ProcessOutcome::Failed => {
            ctx.log(INSTALL_FAILED);
            Ok(Some(StepResult::Failed))
        }
    }
}

struct SlowActivation<'a> {
    inputs: &'a MiseInputs,
    key: &'a ToolsKey,
    store_key: &'a ToolsStoreKey,
    activation: &'a ActivationDigest,
    writer: &'a StoreWriter,
    temp: &'a PinnedTemp,
}

async fn mise_action(
    inputs: &MiseInputs,
    facts: &TrustedFacts,
    writer: &StoreWriter,
    ctx: &mut StepContext<'_>,
) -> Result<StepResult, ExecError> {
    let accepted = match inputs.binary_only {
        Some(_) => None,
        None => Some(enforce_locked_mise_policy(ctx, facts, &inputs.install_args).await?),
    };
    let files = read_key_files(facts)?;
    let platform = MisePlatform::new(std::env::consts::OS, std::env::consts::ARCH).lock_key();
    let store_key = ToolsStoreKey::of(
        &platform,
        &inputs.version,
        files.lock.as_deref().map(str::as_bytes),
        files.rust_toolchain.as_deref().map(str::as_bytes),
    );
    let tools = resolve(&store_root().join("tools"));
    let temp = ctx.roots.temp_dir()?;
    let source = select(&temp, &tools, &store_key, inputs).await?;
    if let Some(directory) = &inputs.binary_only {
        require_runner_temp(directory, ctx)?;
    }
    let store = match &source {
        ToolsSource::Job(install) => {
            let verified = verify_inputs(inputs)?;
            let store = install.create_homes(&temp, verified.digest()).await?;
            let fetched = provision(ctx, inputs, &verified, &install.binary).await?;
            if fetched == Fetched::Cancelled {
                return Ok(StepResult::Cancelled);
            }
            Some(store)
        }
        ToolsSource::Host(_) => None,
    };
    let Some(accepted) = &accepted else {
        if let Some(store) = &store {
            store.confirm().await?;
        }
        return binary_only(ctx, source.install()).await;
    };
    let activation = ActivationDigest::of(&accepted.config);
    let key = ToolsKey::of(&store_key, &activation);
    let owner = crate::broker::cache::cache_owner_hash(facts);
    if let ToolsSource::Host(_) = &source
        && let Some(opened) = tools::open_tools(&tools)?
        && let Some(index) = index::load(&opened, &owner, &key, &store_key, &activation)?
    {
        warm::verify_read_only(&source, &tools, &owner, key.as_str()).await?;
        create_shims(&temp)?;
        let binary = &source.install().binary;
        let mut allowed = vec![binary.clone()];
        if let Ok(real) = std::fs::canonicalize(binary)
            && real != *binary
        {
            allowed.push(real);
        }
        validate_shims(&shims_dir(&temp), allowed, ctx.cancel.as_ref()).await?;
        ctx.log(&format!(
            "velnor: tools {} ready (installed nothing)",
            key.as_str()
        ));
        warm::export_index(ctx, &source, &index, inputs, accepted.route, &temp).await?;
        return Ok(StepResult::Succeeded);
    }
    let slow = SlowActivation {
        inputs,
        key: &key,
        store_key: &store_key,
        activation: &activation,
        writer,
        temp: &temp,
    };
    slow_activation(ctx, source, accepted, store, &slow).await
}

async fn publish_index(
    writer: &StoreWriter,
    data: &ActivationData,
    slow: &SlowActivation<'_>,
) -> Result<(), String> {
    let request = Request::PublishToolsIndex {
        tools_key: slow.key.as_str().to_owned(),
        store_key: slow.store_key.as_str().to_owned(),
        activation_digest: slow.activation.as_str().to_owned(),
        mise_version: slow.inputs.version.clone(),
        bin_dirs: data.bin_dirs.clone(),
        env_exports: data.env_exports.clone(),
        tool_versions: data.tool_versions.clone(),
        mbx_cargo_shim_target: data.mbx_cargo_shim_target.clone(),
    };
    match writer.request(request).await {
        Response::Published { .. } | Response::AlreadyExists | Response::Done { .. } => Ok(()),
        Response::Denied(reason) => Err(format!("denied: {reason}")),
        Response::Failed { message } => Err(message),
        other => Err(format!("unexpected broker answer: {other:?}")),
    }
}

async fn slow_activation(
    ctx: &mut StepContext<'_>,
    source: ToolsSource,
    accepted: &AcceptedConfig,
    store: Option<JobStore>,
    slow: &SlowActivation<'_>,
) -> Result<StepResult, ExecError> {
    let isolation = Isolation::create(slow.temp, accepted)?;
    if matches!(source, ToolsSource::Host(_)) {
        create_shims(slow.temp)?;
    }
    let mise = Mise::new(source.install(), &isolation, store);
    mise.guard(ctx.cancel.as_ref()).await?;
    let loaded = mise.capture(ctx, &["config", "ls", "--json"]).await?;
    require_sole_config(&isolation.config_file(), &loaded)?;
    match &source {
        ToolsSource::Host(_) => ctx.log(&format!(
            "velnor: tools {} ready (installed nothing)",
            slow.key.as_str()
        )),
        ToolsSource::Job(_) => {
            if slow.inputs.install
                && let Some(stopped) =
                    install_into_job(ctx, &mise, slow.inputs, accepted.route).await?
            {
                return Ok(stopped);
            }
            ctx.log(&format!(
                "velnor: tools {} not in the host store; installed into this job",
                slow.key.as_str()
            ));
        }
    }
    source.require_read_only(false).await?;
    let data = export(ctx, &mise, &source, accepted.route, slow.temp, slow.inputs).await?;
    if let (Some(data), ToolsSource::Host(_)) = (&data, &source)
        && let Err(error) = publish_index(slow.writer, data, slow).await
    {
        ctx.log(&format!("mise: the tools index was not published: {error}"));
    }
    isolation.remove().await?;
    Ok(StepResult::Succeeded)
}

struct MiseAction {
    facts: Result<TrustedFacts, String>,
    store: Arc<StoreWriter>,
}

impl MiseAction {
    fn accepted(
        &self,
        reference: &str,
        inputs: &BTreeMap<String, InputValue>,
    ) -> Result<(MiseInputs, &TrustedFacts), ExecError> {
        require_pinned_revision(reference)?;
        let inputs = MiseInputs::validate(inputs)?;
        let facts = self
            .facts
            .as_ref()
            .map_err(|reason| ExecError::Invalid(reason.clone()))?;
        Ok((inputs, facts))
    }
}

impl BuiltinAction for MiseAction {
    fn id(&self) -> ActionId {
        ActionId::MiseAction
    }

    fn handles(&self, reference: &str) -> bool {
        super::names_repository(reference, ACTION)
    }

    fn problem(&self, reference: &str, inputs: &DeclaredInputs) -> Option<String> {
        match inputs {
            DeclaredInputs::Known(inputs) => {
                self.accepted(reference, inputs).err().map(super::reason)
            }
            DeclaredInputs::Unknown(UnknownInputs::Whole) => Some(
                "jdx/mise-action cannot validate an expression-valued 'with:' in velnor-runner"
                    .to_owned(),
            ),
            DeclaredInputs::Unknown(UnknownInputs::Name) => Some(
                "jdx/mise-action cannot validate an expression-valued input name in 'with:' in velnor-runner"
                    .to_owned(),
            ),
        }
    }

    fn run<'a>(&'a self, ctx: &'a mut StepContext<'_>) -> StepFuture<'a> {
        async move {
            let given = ctx
                .inputs
                .iter()
                .map(|(name, value)| (name.clone(), InputValue::Literal(value.clone())))
                .collect();
            let (inputs, facts) = self.accepted(&ctx.reference, &given)?;
            ctx.set_output("cache-hit", "false");
            Ok((mise_action(&inputs, facts, &self.store, ctx).await?, None))
        }
        .boxed()
    }
}
