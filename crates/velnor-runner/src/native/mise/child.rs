// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::path::PathBuf;

use super::isolation::Isolation;
use super::source::Install;
use super::store::JobStore;
use crate::exec::{ExecError, ProcessOutcome, StepContext};

pub(super) struct Mise {
    program: String,
    cwd: PathBuf,
    env: Vec<(String, String)>,
    inherited_path: String,
    store: Option<JobStore>,
}

impl Mise {
    pub(super) fn new(install: &Install, isolation: &Isolation, store: Option<JobStore>) -> Self {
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
            store,
        }
    }

    pub(super) fn inherited_path(&self) -> &str {
        &self.inherited_path
    }

    pub(super) async fn guard(&self) -> Result<(), ExecError> {
        match &self.store {
            Some(store) => store.refuse_escapes().await,
            None => Ok(()),
        }
    }

    async fn prepare(&self) -> Result<(), ExecError> {
        match &self.store {
            Some(store) => store.confirm().await,
            None => Ok(()),
        }
    }

    async fn spawn(&self, ctx: &mut StepContext<'_>, args: &[&str]) -> Result<String, ExecError> {
        let words: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
        let bytes = ctx
            .capture_bytes((&self.program, &words, &self.cwd, &self.env), false)
            .await?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    pub(super) async fn capture(
        &self,
        ctx: &mut StepContext<'_>,
        args: &[&str],
    ) -> Result<String, ExecError> {
        self.prepare().await?;
        self.spawn(ctx, args).await
    }

    pub(super) async fn attempt(
        &self,
        ctx: &mut StepContext<'_>,
        args: &[&str],
    ) -> Result<Option<String>, ExecError> {
        self.prepare().await?;
        match self.spawn(ctx, args).await {
            Ok(text) => Ok(Some(text)),
            Err(ExecError::Cancelled) => Err(ExecError::Cancelled),
            Err(_) => Ok(None),
        }
    }

    pub(super) async fn json(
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

    pub(super) async fn run(
        &self,
        ctx: &mut StepContext<'_>,
        args: &[String],
    ) -> Result<ProcessOutcome, ExecError> {
        self.prepare().await?;
        let spec = (
            self.program.as_str(),
            args,
            self.cwd.as_path(),
            self.env.as_slice(),
        );
        ctx.run_exact(spec, false).await
    }
}
