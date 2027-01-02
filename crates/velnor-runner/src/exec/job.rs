// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use super::adapter::{AdapterCall, AdapterRegistry, Stuck, invoke_post, post_timeout};
use super::cancel::Groups;
use super::commands;
use super::context::{JobContext, StepEntry};
use super::contexts::{github_token, set_output};
use super::evaluate;
use super::execute::{Executed, PendingPost};
use super::issues::Issues;
use super::mask::{self, Masker};
use super::output::Output;
use super::preflight::problems;
use super::sink::LogSink;
use super::step_context::ResultsScope;
use super::step_info::{context_id, continue_on_error, skipped_name, step_environment, step_name};
use super::{
    AnnotationLevel, ExecError, JobCancel, JobResult, JobRun, RunOptions, StepRecord, StepResult,
};
use crate::expr::JobStatus;
use crate::job_message::{ActionStep, AgentJobRequestMessage};

mod environment;

const STUCK_LINE: &str = "a native step left a worker running past the cancellation grace; the job ends without running further steps";

pub(super) struct Job<'a> {
    pub(super) options: &'a RunOptions,
    pub(super) adapters: &'a AdapterRegistry,
    pub(super) groups: Groups,
    pub(super) ctx: JobContext,
    pub(super) message: &'a AgentJobRequestMessage,
    pub(super) cancel: JobCancel,
    pub(super) stuck: Stuck,
    pub(super) pending_posts: Vec<PendingPost>,
    status: JobStatus,
}

fn reject(out: &mut Output<'_>, lines: &[String]) {
    for line in lines {
        out.message(line);
        out.annotate(AnnotationLevel::Error, line.clone());
    }
}

pub async fn run_job(
    message: &AgentJobRequestMessage,
    options: &RunOptions,
    adapters: &AdapterRegistry,
    sink: &mut dyn LogSink,
    cancel: JobCancel,
) -> JobRun {
    let mut run = JobRun {
        result: JobResult::Failed,
        steps: Vec::new(),
        outputs: BTreeMap::new(),
        environment_url: None,
        annotations: Vec::new(),
        control: None,
    };
    let mut held_control = None;
    let mut masker = Masker::default();
    let loaded = mask::load(&mut masker, message);
    let mut issues = Issues::default();
    let mut out = Output {
        number: 0,
        sink,
        masker: &mut masker,
        issues: &mut issues,
    };
    let started = match loaded {
        Ok(()) => JobContext::new(message, options).await,
        Err(error) => Err(error),
    };
    match started {
        Err(error) => reject(&mut out, &[error.to_string()]),
        Ok(ctx) => {
            held_control = ctx.held_control();
            let unsupported: Vec<String> = problems(message, adapters, &ctx)
                .into_iter()
                .map(|problem| format!("unsupported: {problem}"))
                .collect();
            if unsupported.is_empty() {
                let mut job = Job {
                    message,
                    options,
                    adapters,
                    cancel,
                    stuck: Stuck::new(),
                    groups: Groups::new(ctx.tracking()),
                    ctx,
                    pending_posts: Vec::new(),
                    status: JobStatus::Success,
                };
                job.execute_all(&mut out, &mut run).await;
            } else {
                reject(&mut out, &unsupported);
            }
        }
    }
    run.annotations = issues.into_items();
    run.control = held_control;
    let workspace = options.workspace.to_str();
    for annotation in &mut run.annotations {
        if let Some(workspace) = workspace {
            commands::relativize(annotation, workspace);
        }
        mask::mask_annotation(&masker, annotation);
    }
    let logged = JobRun {
        outputs: run
            .outputs
            .iter()
            .map(|(name, value)| (masker.mask(name).into_owned(), value.clone()))
            .collect(),
        ..run.clone()
    };
    sink.job_finished(&logged);
    run
}

impl Job<'_> {
    async fn execute_all(&mut self, out: &mut Output<'_>, run: &mut JobRun) {
        for (index, step) in self.message.steps.iter().enumerate() {
            let number = u32::try_from(index + 1).unwrap_or(u32::MAX);
            let record = self.run_step(number, step, out).await;
            run.steps.push(record);
            if self.stuck.is_set() {
                self.abandon(index + 1, out, run).await;
                break;
            }
        }
        self.run_posts(out).await;
        self.collect_outputs(out, run).await;
        self.collect_environment_url(out, run).await;
        self.groups.finish().await;
        run.result = match self.status {
            JobStatus::Success => JobResult::Succeeded,
            JobStatus::Failure => JobResult::Failed,
            JobStatus::Cancelled => JobResult::Cancelled,
        };
    }

    async fn run_posts(&mut self, out: &mut Output<'_>) {
        while let Some(pending) = self.pending_posts.pop() {
            if self.stuck.is_set() {
                break;
            }
            let Some(adapter) = self.adapters.by_id(pending.action) else {
                continue;
            };
            out.enter(pending.number);
            let call = AdapterCall {
                reference: pending.reference,
                inputs: pending.inputs,
                env: pending.env,
                job: self.ctx.facts(),
                workspace: &self.options.workspace,
                temp: &self.options.temp,
                roots: self.ctx.roots(),
                github_token: github_token(self.message),
                cancel: None,
                timeout: post_timeout(),
                groups: &self.groups,
                results: ResultsScope::from_message(self.message),
                stuck: self.stuck.clone(),
            };
            let (result, outputs) = invoke_post(adapter, call, pending.state, out).await;
            if result == StepResult::Failed && self.status == JobStatus::Success {
                self.status = JobStatus::Failure;
            }
            if !outputs.is_empty()
                && let Some(id) = pending.context_id
            {
                self.ctx.merge_step_outputs(&id, &outputs);
            }
        }
        if self.cancel.is_cancelled() {
            self.status = self.interrupted_status();
        }
    }

    async fn abandon(&mut self, from: usize, out: &mut Output<'_>, run: &mut JobRun) {
        out.message(STUCK_LINE);
        self.status = self.interrupted_status();
        for (index, step) in self.message.steps.iter().enumerate().skip(from) {
            let number = u32::try_from(index + 1).unwrap_or(u32::MAX);
            out.enter(number);
            let record = self.skip(number, step, out).await;
            run.steps.push(record);
        }
    }

    async fn collect_outputs(&mut self, out: &mut Output<'_>, run: &mut JobRun) {
        let Some(token) = self.message.job_outputs.as_ref() else {
            return;
        };
        out.enter(0);
        let mapped = match self.ctx.expr_env(self.status, &[]) {
            Ok(env) => evaluate::mapping(token, &env)
                .await
                .map_err(ExecError::from),
            Err(error) => Err(error),
        };
        match mapped {
            Ok(outputs) => {
                let mut unique = Vec::new();
                for (name, value) in &outputs {
                    set_output(&mut unique, name, value);
                }
                for (name, value) in unique.into_iter().filter(|(_, value)| !value.is_empty()) {
                    if out.masker.reveals(&value) {
                        let warning = format!("Skip output '{name}' since it may contain secret.");
                        out.message(&warning);
                        out.annotate(AnnotationLevel::Warning, warning);
                    } else {
                        run.outputs.insert(name, value);
                    }
                }
            }
            Err(error) => {
                out.message(&error.to_string());
                out.annotate(AnnotationLevel::Error, error.to_string());
                if self.status == JobStatus::Success {
                    self.status = JobStatus::Failure;
                }
            }
        }
    }

    async fn forgives(
        &self,
        step: &ActionStep,
        vars: &[(String, String)],
        out: &mut Output<'_>,
    ) -> bool {
        match self.ctx.expr_env(self.status, vars) {
            Ok(env) => continue_on_error(step, &env, out).await,
            Err(error) => {
                out.message(&error.to_string());
                false
            }
        }
    }

    async fn run_step(
        &mut self,
        number: u32,
        step: &ActionStep,
        out: &mut Output<'_>,
    ) -> StepRecord {
        out.enter(number);
        if !step.enabled || self.cancel.is_shutdown() {
            return self.skip(number, step, out).await;
        }
        let already_cancelled = self.cancel.is_cancelled();
        if already_cancelled {
            self.status = self.interrupted_status();
        }
        let prepared = self.ctx.begin_step(step);
        let step_env = match self.ctx.expr_env(self.status, &[]) {
            Ok(env) => step_environment(step, &env).await,
            Err(error) => Err(error),
        };
        let step_vars = step_env.as_deref().unwrap_or_default().to_vec();
        let (env, step_env) = match self.ctx.expr_env(self.status, &step_vars) {
            Ok(env) => (env, step_env),
            Err(error) => (self.ctx.base_env(), step_env.and(Err(error))),
        };
        let name = out.masker.mask(&step_name(step, &env).await).into_owned();
        let mut record = StepRecord {
            number,
            context_id: context_id(step).map(str::to_owned),
            name,
            outcome: StepResult::Skipped,
            conclusion: StepResult::Skipped,
            summary_path: None,
            summary: None,
        };
        let condition_text = step.condition.as_deref().unwrap_or_default();
        let condition = match &step_env {
            Err(_) => Ok(true),
            Ok(_) => evaluate::condition(condition_text, &env).await,
        };
        let condition_failed = condition.is_err() || step_env.is_err();
        let mut outputs = Vec::new();
        if !matches!(condition, Ok(false)) {
            out.sink.step_started(number, &record.name);
            let executed = match (condition, prepared, step_env) {
                (Ok(_), Ok(()), Ok(step_env)) => {
                    self.execute_watched(step, step_env, &env, &step_vars, already_cancelled, out)
                        .await
                }
                (Err(error), _, _) => Err(error.into()),
                (_, Err(error), _) | (_, _, Err(error)) => Err(error),
            };
            let executed = executed.unwrap_or_else(|error| {
                out.message(&error.to_string());
                out.annotate(AnnotationLevel::Error, error.to_string());
                Executed {
                    result: StepResult::Failed,
                    outputs: Vec::new(),
                    summary: None,
                    env: Vec::new(),
                }
            });
            outputs = executed.outputs;
            if let Some(summary) = executed.summary {
                record.summary_path = Some(summary.shown);
                record.summary = Some(summary.body);
            }
            record.outcome = executed.result;
            let forgiven = executed.result == StepResult::Failed
                && !condition_failed
                && self
                    .forgives(
                        step,
                        &[step_vars.as_slice(), executed.env.as_slice()].concat(),
                        out,
                    )
                    .await;
            record.conclusion = if forgiven {
                StepResult::Succeeded
            } else {
                executed.result
            };
        }
        self.finish_step(record, outputs, out)
    }

    async fn skip(&mut self, number: u32, step: &ActionStep, out: &mut Output<'_>) -> StepRecord {
        let name = if step.enabled {
            step_name(step, &self.ctx.base_env()).await
        } else {
            skipped_name(step)
        };
        let record = StepRecord {
            number,
            context_id: context_id(step).map(str::to_owned),
            name: out.masker.mask(&name).into_owned(),
            outcome: StepResult::Skipped,
            conclusion: StepResult::Skipped,
            summary_path: None,
            summary: None,
        };
        self.finish_step(record, Vec::new(), out)
    }

    fn finish_step(
        &mut self,
        record: StepRecord,
        outputs: Vec<(String, String)>,
        out: &mut Output<'_>,
    ) -> StepRecord {
        if self.cancel.is_cancelled() {
            self.status = self.interrupted_status();
        }
        out.sink.step_finished(record.number, record.outcome);
        self.settle(&record, outputs);
        record
    }

    fn interrupted_status(&self) -> JobStatus {
        if self.cancel.is_shutdown() && !self.cancel.is_job_cancel() {
            JobStatus::Failure
        } else {
            JobStatus::Cancelled
        }
    }

    fn settle(&mut self, record: &StepRecord, outputs: Vec<(String, String)>) {
        match record.conclusion {
            StepResult::Failed if self.status == JobStatus::Success => {
                self.status = JobStatus::Failure;
            }
            StepResult::Cancelled => self.status = self.interrupted_status(),
            _ => {}
        }
        if let Some(id) = &record.context_id {
            self.ctx.record_step(
                id,
                StepEntry {
                    outcome: record.outcome,
                    conclusion: record.conclusion,
                    outputs,
                },
            );
        }
    }
}
