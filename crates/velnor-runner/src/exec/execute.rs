// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;

use super::adapter::{ActionState, AdapterCall, invoke};
use super::contexts::{github_token, set_output};
use super::env_files::{Collected, FileCommands, SavedSummary, failure, save_summary};
use super::evaluate;
use super::job::Job;
use super::output::Output;
use super::preflight::reference;
use super::shell;
use super::step::{Limits, ScriptStep, run_script};
use super::step_context::ResultsScope;
use super::step_info::step_timeout;
use super::timeout::{Survival, Timeout, settle, stop_unless_surviving};
use super::{ActionId, AnnotationLevel, ExecError, Inputs, JobCancel, StepResult};
use crate::expr::{ExprEnv, JobStatus};
use crate::job_message::ActionStep;

pub(super) struct Executed {
    pub(super) result: StepResult,
    pub(super) outputs: Vec<(String, String)>,
    pub(super) summary: Option<SavedSummary>,
    pub(super) env: Vec<(String, String)>,
}

type Ran = Result<(StepResult, Vec<(String, String)>, Option<PendingPost>), ExecError>;

pub(super) struct PendingPost {
    pub(super) number: u32,
    pub(super) action: ActionId,
    pub(super) context_id: Option<String>,
    pub(super) reference: String,
    pub(super) inputs: Inputs,
    pub(super) env: std::collections::BTreeMap<String, String>,
    pub(super) state: ActionState,
}

impl Job<'_> {
    pub(super) async fn execute_watched(
        &mut self,
        step: &ActionStep,
        step_env: Vec<(String, String)>,
        env: &ExprEnv,
        step_vars: &[(String, String)],
        already_cancelled: bool,
        out: &mut Output<'_>,
    ) -> Result<Executed, ExecError> {
        let halt = JobCancel::new();
        let survival = if already_cancelled {
            None
        } else {
            Some(Survival::new(
                step.condition.as_deref().unwrap_or_default(),
                self.ctx.expr_env(JobStatus::Cancelled, step_vars)?,
            ))
        };
        let watcher = stop_unless_surviving(self.cancel.clone(), halt.clone(), survival.as_ref());
        tokio::select! {
            executed = self.execute(step, step_env, env, (Some(&halt), survival.as_ref()), out) => executed,
            never = watcher => match never {},
        }
    }

    async fn execute(
        &mut self,
        step: &ActionStep,
        step_env: Vec<(String, String)>,
        env: &ExprEnv,
        (cancel, survival): (Option<&JobCancel>, Option<&Survival<'_>>),
        out: &mut Output<'_>,
    ) -> Result<Executed, ExecError> {
        let timeout = Timeout::start(step_timeout(step, env, out).await);
        let files = FileCommands::create(&self.ctx.roots())?;
        let variables = files.variables()?;
        let process_env = self.ctx.process_env(&step_env, &variables);
        let limits = Limits {
            timeout,
            cancel,
            groups: &self.groups,
        };
        let ran = if let Some(reference) = reference(step) {
            self.run_adapter(step, &reference, env, &process_env, &limits, out)
                .await
        } else {
            self.run_script_step(step, env, process_env, &limits, out)
                .await
        };
        let (result, adapter_outputs, post) = match ran {
            Ok(done) => done,
            Err(error) => {
                out.message(&error.to_string());
                out.annotate(AnnotationLevel::Error, error.to_string());
                (StepResult::Failed, Vec::new(), None)
            }
        };
        if let Some(post) = post {
            self.pending_posts.push(post);
        }
        let result = settle(result, survival, &self.cancel, timeout, out).await;
        let collected = files.collect().await;
        Ok(self.finish(result, adapter_outputs, collected, out))
    }

    async fn run_script_step(
        &self,
        step: &ActionStep,
        env: &ExprEnv,
        process_env: Vec<(String, String)>,
        limits: &Limits<'_>,
        out: &mut Output<'_>,
    ) -> Ran {
        let script = ScriptStep {
            script: evaluate::input(step.inputs.as_ref(), "script", env)
                .await?
                .unwrap_or_default(),
            shell: shell::resolve(step, &self.ctx, env).await?,
            dir: self.working_directory(step, env).await?,
            env: process_env,
        };
        let temp = self.ctx.roots().temp_dir()?;
        let result = run_script(&script, &temp, limits, out).await?;
        Ok((result, Vec::new(), None))
    }

    async fn working_directory(
        &self,
        step: &ActionStep,
        env: &ExprEnv,
    ) -> Result<PathBuf, ExecError> {
        let chosen = match evaluate::input(step.inputs.as_ref(), "workingDirectory", env).await? {
            Some(directory) => Some(directory),
            None => evaluate::input(step.inputs.as_ref(), "working-directory", env).await?,
        };
        let directory = match chosen.filter(|directory| !directory.is_empty()) {
            Some(directory) => Some(directory),
            None => self.ctx.default_run("working-directory").map(str::to_owned),
        };
        Ok(directory.map_or_else(
            || self.options.workspace.clone(),
            |directory| self.options.workspace.join(directory),
        ))
    }

    async fn run_adapter(
        &self,
        step: &ActionStep,
        reference: &str,
        env: &ExprEnv,
        process_env: &[(String, String)],
        limits: &Limits<'_>,
        out: &mut Output<'_>,
    ) -> Ran {
        let adapter = self
            .adapters
            .find(reference)
            .ok_or_else(|| ExecError::Unsupported(format!("uses {reference}")))?;
        let action = adapter.id();
        let inputs: Inputs = match step.inputs.as_ref() {
            Some(inputs) => evaluate::inputs(inputs, env).await?.into_iter().collect(),
            None => Inputs::default(),
        };
        let state_inputs = inputs.clone();
        let state_env = process_env.iter().cloned().collect();
        let call = AdapterCall {
            reference: reference.to_owned(),
            inputs: inputs.clone(),
            env: process_env.iter().cloned().collect(),
            job: self.ctx.facts(),
            workspace: &self.options.workspace,
            temp: &self.options.temp,
            roots: self.ctx.roots(),
            github_token: github_token(self.message),
            cancel: limits.cancel.cloned(),
            timeout: limits.timeout,
            groups: limits.groups,
            results: ResultsScope::from_message(self.message),
            stuck: self.stuck.clone(),
        };
        let (result, outputs, state) = invoke(adapter, call, out).await?;
        let post = state.map(|state| PendingPost {
            number: out.number,
            action,
            context_id: super::step_info::context_id(step).map(str::to_owned),
            reference: reference.to_owned(),
            inputs: state_inputs,
            env: state_env,
            state,
        });
        Ok((result, outputs, post))
    }

    fn finish(
        &mut self,
        result: StepResult,
        adapter_outputs: Vec<(String, String)>,
        collected: Collected,
        out: &mut Output<'_>,
    ) -> Executed {
        let mut result = result;
        let command_failed = out.issues.take_command_failure();
        let mut failures = collected.failures;
        let summary = match self
            .ctx
            .roots()
            .temp_dir()
            .map_err(|error| ExecError::Invalid(error.to_string()))
            .and_then(|temp| save_summary(&temp, &collected.summary, out))
        {
            Ok(summary) => summary,
            Err(error) => {
                failures.extend(failure("step_summary", &error));
                None
            }
        };
        if (command_failed || !failures.is_empty()) && result == StepResult::Succeeded {
            result = StepResult::Failed;
        }
        for failure in &failures {
            out.message(failure);
            out.annotate(AnnotationLevel::Error, failure.clone());
        }
        let mut writes = Vec::new();
        for (name, value) in collected.env {
            if name.eq_ignore_ascii_case("NODE_OPTIONS") {
                out.annotate(
                    AnnotationLevel::Error,
                    "Can't store NODE_OPTIONS output parameter using '$GITHUB_ENV' command.",
                );
            } else {
                writes.push((name, value));
            }
        }
        self.ctx.apply_env(&writes);
        self.ctx.prepend_path(&collected.path);
        let mut outputs = adapter_outputs;
        for (name, value) in &collected.outputs {
            set_output(&mut outputs, name, value);
        }
        Executed {
            result,
            outputs,
            summary,
            env: writes,
        }
    }
}
