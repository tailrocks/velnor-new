// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

mod archive;
mod cas;
mod fetch;
mod inputs;

use std::collections::BTreeMap;
use std::fs::File;
use std::os::unix::fs::DirBuilderExt as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use futures_util::FutureExt as _;
use uuid::Uuid;

use self::archive::{extract_member, open_archive_file};
use self::fetch::{Downloader, download};
use self::inputs::{Resolved, require_inputs, resolve};
use crate::broker::StoreWriter;
use crate::broker::facts::CommitId;
use crate::exec::{
    ActionId, BuiltinAction, DeclaredInputs, ExecError, InputValue, StepContext, StepFuture,
    StepResult, UnknownInputs, append,
};
use crate::store::store_root;

const PREFIX: &str = "tailrocks/velnor-new/actions/setup-velnor";
const SEED_ROOT: &str = "/opt/velnor/seed";
#[cfg(feature = "test-support")]
const SEED_ROOT_VARIABLE: &str = "VELNOR_TEST_SEED_ROOT";

pub(super) struct SetupVelnor {
    pub(super) store: Arc<StoreWriter>,
}

fn require_pin(reference: &str) -> Result<(), ExecError> {
    let sha = reference.split_once('@').map_or(reference, |(_, sha)| sha);
    CommitId::try_from(sha.to_owned()).map(|_| ()).map_err(|_| {
        ExecError::Invalid(format!(
            "setup-velnor reference '{sha}' is not a 40 digit commit sha"
        ))
    })
}

fn fail(ctx: &mut StepContext<'_>, message: &str) -> StepResult {
    ctx.log(&format!("::error title=setup-velnor::{message}"));
    StepResult::Failed
}

fn create_private_dir(path: &Path) -> Result<(), ExecError> {
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(path)
        .map_err(|source| ExecError::io(format!("create {}", path.display()), source))
}

fn seed_root() -> PathBuf {
    #[cfg(feature = "test-support")]
    if let Some(path) = std::env::var_os(SEED_ROOT_VARIABLE).filter(|value| !value.is_empty()) {
        return PathBuf::from(path);
    }
    PathBuf::from(SEED_ROOT)
}

async fn activate(
    ctx: &mut StepContext<'_>,
    version: &str,
    directory: &Path,
) -> Result<StepResult, ExecError> {
    let github_env = ctx.env.get("GITHUB_ENV").cloned().unwrap_or_default();
    let github_path = ctx.env.get("GITHUB_PATH").cloned().unwrap_or_default();
    let shown = directory.to_string_lossy().into_owned();
    append(
        Path::new(&github_env),
        format!("VELNOR_CI_BIN={shown}\n").as_bytes(),
    )
    .await?;
    append(Path::new(&github_path), format!("{shown}\n").as_bytes()).await?;
    ctx.log(&format!("velnor: velnor-ci {version} ready in {shown}"));
    Ok(StepResult::Succeeded)
}

fn archive_file(seed_root: &Path, resolved: &Resolved) -> PathBuf {
    seed_root
        .join("velnor-ci")
        .join(&resolved.version)
        .join(&resolved.archive)
}

async fn from_seed(
    ctx: &mut StepContext<'_>,
    resolved: &Resolved,
) -> Result<Option<File>, ExecError> {
    let path = archive_file(&seed_root(), resolved);
    if std::fs::symlink_metadata(&path).is_err() {
        return Ok(None);
    }
    let name = resolved.archive.clone();
    let expected = resolved.expected.clone();
    let checked = tokio::task::spawn_blocking(move || open_archive_file(&path, &name, &expected))
        .await
        .map_err(|error| ExecError::Invalid(format!("the seed check task failed: {error}")))?;
    match checked {
        Ok(file) => Ok(Some(file)),
        Err(reason) => {
            ctx.log(&format!(
                "::warning title=setup-velnor::{reason}; ignoring the seed archive"
            ));
            Ok(None)
        }
    }
}

async fn from_download(
    ctx: &mut StepContext<'_>,
    resolved: &Resolved,
    staging: &Path,
) -> Result<Result<File, String>, ExecError> {
    let downloader = Downloader {
        version: &resolved.version,
        archive: &resolved.archive,
        expected: &resolved.expected,
        staging,
        cancel: ctx.cancel.clone(),
    };
    let mut pending = Vec::new();
    let fetched = download(&downloader, |line| pending.push(line.to_owned())).await;
    for line in pending {
        ctx.log(&line);
    }
    Ok(fetched)
}

impl SetupVelnor {
    async fn materialize(
        &self,
        ctx: &mut StepContext<'_>,
        resolved: &Resolved,
        staging: &Path,
    ) -> Result<StepResult, ExecError> {
        let temp = ctx.env.get("RUNNER_TEMP").cloned().unwrap_or_default();
        let temp = PathBuf::from(temp);
        let archive = match from_seed(ctx, resolved).await? {
            Some(file) => file,
            None => match from_download(ctx, resolved, staging).await? {
                Ok(file) => file,
                Err(message) if message == "the step was cancelled" => {
                    return Ok(StepResult::Cancelled);
                }
                Err(message) => return Ok(fail(ctx, &message)),
            },
        };
        let binary_dir = temp.join(format!("velnor-ci-bin-{}", Uuid::new_v4().simple()));
        create_private_dir(&binary_dir)?;
        let extracted = {
            let archive_copy = archive.try_clone().map_err(|error| {
                ExecError::Invalid(format!("duplicate the archive handle: {error}"))
            })?;
            let directory = binary_dir.clone();
            tokio::task::spawn_blocking(move || extract_member(&archive_copy, &directory))
                .await
                .map_err(|error| {
                    ExecError::Invalid(format!("the extraction task failed: {error}"))
                })?
        };
        let binary_digest = match extracted {
            Ok(digest) => digest,
            Err(failure) => {
                let _ = tokio::fs::remove_dir_all(&binary_dir).await;
                let message = failure.message(&resolved.archive);
                return Ok(fail(ctx, &message));
            }
        };
        let bin_path = binary_dir.join("velnor-ci");
        if cas::verify_binary(&bin_path).is_err() {
            let _ = tokio::fs::remove_dir_all(&binary_dir).await;
            return Ok(fail(ctx, "the extracted velnor-ci is not a regular file"));
        }
        let published = self
            .store
            .publish_tool(&resolved.expected, &binary_digest, &archive)
            .await;
        match (published, cas::ready(&store_root(), &resolved.expected)?) {
            (Ok(()), Some(cas_dir)) => {
                let _ = tokio::fs::remove_dir_all(&binary_dir).await;
                activate(ctx, &resolved.version, &cas_dir).await
            }
            (Err(reason), _) => {
                ctx.log(&format!(
                    "::warning title=setup-velnor::could not publish velnor-ci {} to the tool store: {reason}",
                    resolved.version
                ));
                activate(ctx, &resolved.version, &binary_dir).await
            }
            (Ok(()), None) => activate(ctx, &resolved.version, &binary_dir).await,
        }
    }
}

impl BuiltinAction for SetupVelnor {
    fn id(&self) -> ActionId {
        ActionId::SetupVelnor
    }

    fn handles(&self, reference: &str) -> bool {
        super::names_repository(reference, PREFIX)
    }

    fn problem(&self, reference: &str, inputs: &DeclaredInputs) -> Option<String> {
        match inputs {
            DeclaredInputs::Known(inputs) => require_pin(reference)
                .and_then(|()| require_inputs(inputs))
                .err()
                .map(super::reason),
            DeclaredInputs::Unknown(UnknownInputs::Whole) => Some(
                "setup-velnor cannot validate an expression-valued 'with:' in velnor-runner"
                    .to_owned(),
            ),
            DeclaredInputs::Unknown(UnknownInputs::Name) => Some(
                "setup-velnor cannot validate an expression-valued input name in 'with:' in velnor-runner"
                    .to_owned(),
            ),
        }
    }

    fn run<'a>(&'a self, ctx: &'a mut StepContext<'_>) -> StepFuture<'a> {
        async move {
            let admitted: BTreeMap<String, InputValue> = ctx
                .inputs
                .iter()
                .map(|(name, value)| (name.clone(), InputValue::Literal(value.clone())))
                .collect();
            require_pin(&ctx.reference)?;
            require_inputs(&admitted)?;
            let resolved = match resolve(&ctx.inputs, &ctx.env) {
                Ok(resolved) => resolved,
                Err(message) => return Ok((fail(ctx, &message), None)),
            };
            if let Some(cas_dir) = cas::ready(&store_root(), &resolved.expected)? {
                let result = activate(ctx, &resolved.version, &cas_dir).await?;
                return Ok((result, None));
            }
            let temp = ctx.env.get("RUNNER_TEMP").cloned().unwrap_or_default();
            let staging =
                PathBuf::from(temp).join(format!("velnor-ci-staging-{}", Uuid::new_v4().simple()));
            create_private_dir(&staging)?;
            let result = self.materialize(ctx, &resolved, &staging).await;
            let _ = tokio::fs::remove_dir_all(&staging).await;
            Ok((result?, None))
        }
        .boxed()
    }
}
