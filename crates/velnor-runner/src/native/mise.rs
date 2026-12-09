// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
// SPDX-FileContributor: tailrocks/velnor-legacy@1b9fc0388925d21ff44ba1be5027684c38c8e4c9 crates/velnor-runner/src/mise.rs

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use futures_util::FutureExt;
use uuid::Uuid;
use velnor_model::MisePlatform;

mod binary;
mod executable_only;
mod forward;
mod inputs;
mod isolation;
mod key;
mod mounts;
mod paths;
mod pin;
mod readonly;
mod source;
#[cfg(test)]
mod testing;
mod tools;
mod walk;

use self::binary::{Fetched, provision, verify_inputs};
use self::executable_only::{binary_only, require_runner_temp};
use self::forward::{is_forwarded, is_later_step_mise};
use self::inputs::MiseInputs;
use self::isolation::Isolation;
use self::key::ToolsKey;
use self::paths::require_confined;
use self::pin::require_pinned_revision;
use self::source::{Install, ToolsSource, select};
use self::tools::resolve;
use super::composite::SetupVelnor;
use super::mise_lock::{KeyFiles, enforce_locked_mise_policy, read_key_files, require_sole_config};
use super::mise_policy::is_env_name;
use crate::broker::{StoreWriter, TrustedFacts};
use crate::exec::{
    AdapterRegistry, DeclaredInputs, ExecError, InputValue, ProcessOutcome, StepAdapter,
    StepContext, StepFuture, StepResult, UnknownInputs, append,
};
use crate::store::store_root;

const ACTION: &str = "jdx/mise-action";
const PREFIX: &str = "jdx/mise-action@";
const INSTALL_FAILED: &str = "mise install --locked failed; see the mise output above";

pub(super) fn register(registry: &mut AdapterRegistry, store: &Arc<StoreWriter>) {
    registry.register(Box::new(MiseAction {
        facts: store.facts().cloned(),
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

struct Mise {
    program: String,
    cwd: PathBuf,
    env: Vec<(String, String)>,
    inherited_path: String,
}

impl Mise {
    fn new(install: &Install, isolation: &Isolation) -> Self {
        let env = isolation.env(&install.store);
        let inherited_path = env
            .iter()
            .find(|(name, _)| name == "PATH")
            .map_or_default(|(_, value)| value.clone());
        Self {
            program: install.binary.to_string_lossy().into_owned(),
            cwd: isolation.config_dir(),
            env,
            inherited_path,
        }
    }

    async fn capture(&self, ctx: &mut StepContext<'_>, args: &[&str]) -> Result<String, ExecError> {
        let words: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
        let bytes = ctx
            .capture_bytes((&self.program, &words, &self.cwd, &self.env), false)
            .await?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    async fn json(
        &self,
        ctx: &mut StepContext<'_>,
        args: &[&str],
    ) -> Result<BTreeMap<String, String>, ExecError> {
        let output = self.capture(ctx, args).await?;
        let values: BTreeMap<String, serde_json::Value> =
            serde_json::from_str(&output).map_err(|error| {
                ExecError::Invalid(format!("mise {} output: {error}", args.join(" ")))
            })?;
        Ok(values
            .into_iter()
            .filter_map(|(name, value)| {
                let value = value.as_str()?;
                Some((name, value.to_owned()))
            })
            .collect())
    }
}

fn path_additions(computed: &str, current: &str, binary_dir: &str) -> Vec<String> {
    let entries = |path: &str| -> Vec<String> {
        path.split(':')
            .filter(|entry| !entry.is_empty())
            .map(str::to_owned)
            .collect()
    };
    let computed = entries(computed);
    let current = entries(current);
    let prefix = (!current.is_empty())
        .then(|| {
            computed
                .windows(current.len())
                .position(|window| window == current)
        })
        .flatten();
    let additions: Vec<String> = match prefix {
        Some(index) => computed[..index].to_vec(),
        None => computed
            .into_iter()
            .filter(|entry| !current.contains(entry))
            .collect(),
    };
    additions
        .into_iter()
        .filter(|entry| entry != binary_dir)
        .collect()
}

async fn managed_paths(
    ctx: &mut StepContext<'_>,
    mise: &Mise,
) -> Result<Option<Vec<String>>, ExecError> {
    match mise.capture(ctx, &["env", "--paths"]).await {
        Err(ExecError::Cancelled) => Err(ExecError::Cancelled),
        output => Ok(output.ok().map(|text| {
            text.lines()
                .filter(|line| !line.is_empty())
                .map(str::to_owned)
                .collect()
        })),
    }
}

async fn export(
    ctx: &mut StepContext<'_>,
    mise: &Mise,
    source: &ToolsSource,
) -> Result<(), ExecError> {
    let install = source.install();
    let redacted = mise.json(ctx, &["env", "--redacted", "--json"]).await?;
    for value in redacted.values() {
        ctx.add_mask(value);
    }
    let computed = mise.json(ctx, &["env", "--json"]).await?;
    let managed = managed_paths(ctx, mise).await?;
    let github_path = ctx.env.get("GITHUB_PATH").cloned().unwrap_or_default();
    let github_env = ctx.env.get("GITHUB_ENV").cloned().unwrap_or_default();
    let dir = install.store.bin.to_string_lossy().into_owned();
    let mut paths = vec![
        dir.clone(),
        install.store.shims.to_string_lossy().into_owned(),
    ];
    let mut variables = install
        .exports
        .iter()
        .filter(|(name, _)| is_later_step_mise(name))
        .map(|(name, value)| env_command(name, value))
        .collect::<Result<String, _>>()?;
    for (name, value) in &computed {
        if name == "PATH" {
            let mut added = managed
                .clone()
                .unwrap_or_else(|| path_additions(value, &mise.inherited_path, &dir));
            require_confined(&added, &install.store.directories()).await?;
            added.reverse();
            paths.extend(added);
        } else if is_forwarded(name, value, &install.store) {
            variables.push_str(&env_command(name, value)?);
        }
    }
    source.require_read_only(false).await?;
    append(
        Path::new(&github_path),
        (paths.join("\n") + "\n").as_bytes(),
    )
    .await?;
    append(Path::new(&github_env), variables.as_bytes()).await
}

async fn install_into_job(
    ctx: &mut StepContext<'_>,
    mise: &Mise,
    inputs: &MiseInputs,
) -> Result<Option<StepResult>, ExecError> {
    let mut args = vec!["install".to_owned(), "--locked".to_owned()];
    args.extend(inputs.install_args.split_whitespace().map(str::to_owned));
    let spec = (
        mise.program.as_str(),
        args.as_slice(),
        mise.cwd.as_path(),
        mise.env.as_slice(),
    );
    match ctx.run_exact(spec, false).await? {
        ProcessOutcome::Succeeded => Ok(None),
        ProcessOutcome::Cancelled => Ok(Some(StepResult::Cancelled)),
        ProcessOutcome::Failed => {
            ctx.log(INSTALL_FAILED);
            Ok(Some(StepResult::Failed))
        }
    }
}

async fn mise_action(
    inputs: &MiseInputs,
    facts: &TrustedFacts,
    ctx: &mut StepContext<'_>,
) -> Result<StepResult, ExecError> {
    let accepted = match inputs.binary_only {
        Some(_) => None,
        None => Some(enforce_locked_mise_policy(ctx, facts, &inputs.install_args).await?),
    };
    let files = match &accepted {
        Some(accepted) => KeyFiles::from(accepted),
        None => read_key_files(ctx, facts).await?,
    };
    let platform = MisePlatform::new(std::env::consts::OS, std::env::consts::ARCH).lock_key();
    let key = ToolsKey::of(
        &platform,
        &inputs.version,
        files.lock.as_deref().map(str::as_bytes),
        files.rust_toolchain.as_deref().map(str::as_bytes),
    );
    let tools = resolve(&store_root().join("tools"));
    let source = select(ctx, &tools, &key, inputs).await?;
    if let Some(directory) = &inputs.binary_only {
        require_runner_temp(directory, ctx)?;
    }
    if let ToolsSource::Job(install) = &source {
        let verified = verify_inputs(inputs)?;
        install.create_homes().await?;
        let fetched = provision(ctx, inputs, &verified, &install.binary).await?;
        if fetched == Fetched::Cancelled {
            return Ok(StepResult::Cancelled);
        }
    }
    let Some(accepted) = &accepted else {
        return binary_only(ctx, source.install()).await;
    };
    let isolation = Isolation::create(ctx.temp, accepted).await?;
    let mise = Mise::new(source.install(), &isolation);
    let loaded = mise.capture(ctx, &["config", "ls", "--json"]).await?;
    require_sole_config(&isolation.config_file(), &loaded)?;
    match &source {
        ToolsSource::Host(_) => ctx.log(&format!(
            "velnor: tools {} ready (installed nothing)",
            key.as_str()
        )),
        ToolsSource::Job(_) => {
            if let Some(stopped) = install_into_job(ctx, &mise, inputs).await? {
                return Ok(stopped);
            }
            ctx.log(&format!(
                "velnor: tools {} not in the host store; installed into this job",
                key.as_str()
            ));
        }
    }
    source.require_read_only(false).await?;
    export(ctx, &mise, &source).await?;
    isolation.remove().await?;
    Ok(StepResult::Succeeded)
}

#[derive(Debug)]
struct MiseAction {
    facts: Result<TrustedFacts, String>,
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

impl StepAdapter for MiseAction {
    fn handles(&self, reference: &str) -> bool {
        reference.starts_with(PREFIX)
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
            mise_action(&inputs, facts, ctx).await
        }
        .boxed()
    }
}
