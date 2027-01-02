// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use super::adapter::Stuck;
use super::cancel::Groups;
use super::contexts::set_output;
use super::output::Output;
use super::spawn::ExecSpec;
use super::step::{Limits, ProcessSpec, capture, run, run_isolated};
use super::{ExecError, Inputs, JobCancel, JobFacts, StepResult};
use crate::job_message::AgentJobRequestMessage;
use crate::job_path::JobRoots;
use crate::secret::Secret;

pub struct ResultsScope {
    pub url: String,
    pub token: Secret<String>,
    pub run_backend_id: String,
    pub job_backend_id: String,
}

impl std::fmt::Debug for ResultsScope {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ResultsScope")
            .field("url", &self.url)
            .finish_non_exhaustive()
    }
}

impl ResultsScope {
    pub(super) fn from_message(message: &AgentJobRequestMessage) -> Option<Self> {
        let endpoint = message.system_connection().ok()?;
        let url = endpoint.data_string("ResultsServiceUrl")?;
        let token = endpoint
            .authorization
            .as_ref()?
            .parameter_string("AccessToken")?;
        (!url.is_empty() && !token.is_empty()).then(|| Self {
            url: url.to_owned(),
            token: Secret::new(token.to_owned()),
            run_backend_id: message.plan.plan_id.clone(),
            job_backend_id: message.job_id.clone(),
        })
    }
}

pub struct StepContext<'a> {
    pub reference: String,
    pub inputs: Inputs,
    pub env: BTreeMap<String, String>,
    pub job: &'a JobFacts,
    pub workspace: &'a Path,
    pub temp: &'a Path,
    pub(crate) roots: Arc<JobRoots>,
    pub github_token: Option<String>,
    pub cancel: Option<JobCancel>,
    pub results: Option<ResultsScope>,
    pub(crate) stuck: Stuck,
    pub(super) outputs: Vec<(String, String)>,
    pub(super) groups: &'a Groups,
    pub(super) out: &'a mut Output<'a>,
}

impl std::fmt::Debug for StepContext<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("StepContext")
            .field("reference", &self.reference)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProcessOutcome {
    Succeeded,
    Failed,
    Cancelled,
}

impl StepContext<'_> {
    pub(crate) async fn run_isolated(
        &mut self,
        spec: (&str, &[String], &Path, &[(String, String)]),
        quiet: bool,
    ) -> Result<ProcessOutcome, ExecError> {
        self.run_spec(spec, ExecSpec::direct(), true, quiet).await
    }

    pub(crate) async fn run_exact(
        &mut self,
        spec: (&str, &[String], &Path, &[(String, String)]),
        exec: ExecSpec<'_>,
        quiet: bool,
    ) -> Result<ProcessOutcome, ExecError> {
        self.run_spec(spec, exec, false, quiet).await
    }

    async fn run_spec(
        &mut self,
        spec: (&str, &[String], &Path, &[(String, String)]),
        exec: ExecSpec<'_>,
        isolated: bool,
        quiet: bool,
    ) -> Result<ProcessOutcome, ExecError> {
        let (program, args, dir, env) = spec;
        let spec = ProcessSpec {
            program,
            args,
            dir,
            env,
            isolated,
            exec,
            inherit: &[],
        };
        let limits = Limits {
            timeout: None,
            cancel: self.cancel.as_ref(),
            groups: self.groups,
        };
        run_isolated(&spec, &limits, (!quiet).then_some(&mut *self.out)).await
    }

    pub(crate) async fn capture_bytes(
        &mut self,
        spec: (&str, &[String], &Path, &[(String, String)]),
        exec: ExecSpec<'_>,
        isolated: bool,
    ) -> Result<Vec<u8>, ExecError> {
        let (program, args, dir, env) = spec;
        let spec = ProcessSpec {
            program,
            args,
            dir,
            env,
            isolated,
            exec,
            inherit: &[],
        };
        let limits = Limits {
            timeout: None,
            cancel: self.cancel.as_ref(),
            groups: self.groups,
        };
        capture(&spec, &limits).await
    }

    pub(crate) fn add_mask(&mut self, value: &str) {
        self.out.masker.add(value);
    }

    pub fn log(&mut self, text: &str) {
        self.out.line(text);
    }

    pub fn set_output(&mut self, name: impl Into<String>, value: impl Into<String>) {
        set_output(&mut self.outputs, &name.into(), &value.into());
    }

    #[must_use]
    pub fn env_with(&self, extra: &[(String, String)]) -> Vec<(String, String)> {
        let mut merged = self.env.clone();
        merged.extend(extra.iter().cloned());
        merged.into_iter().collect()
    }

    pub async fn run_process(
        &mut self,
        program: &str,
        args: &[String],
        extra_env: &[(String, String)],
    ) -> Result<StepResult, ExecError> {
        let env = self.env_with(extra_env);
        let spec = ProcessSpec {
            program,
            args,
            dir: self.workspace,
            env: &env,
            isolated: false,
            exec: ExecSpec::direct(),
            inherit: &[],
        };
        let limits = Limits {
            timeout: None,
            cancel: self.cancel.as_ref(),
            groups: self.groups,
        };
        run(&spec, &limits, self.out).await
    }

    pub async fn capture(
        &mut self,
        program: &str,
        args: &[String],
        extra_env: &[(String, String)],
    ) -> Result<String, ExecError> {
        let env = self.env_with(extra_env);
        let spec = ProcessSpec {
            program,
            args,
            dir: self.workspace,
            env: &env,
            isolated: false,
            exec: ExecSpec::direct(),
            inherit: &[],
        };
        let limits = Limits {
            timeout: None,
            cancel: self.cancel.as_ref(),
            groups: self.groups,
        };
        let bytes = capture(&spec, &limits).await?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }
}
