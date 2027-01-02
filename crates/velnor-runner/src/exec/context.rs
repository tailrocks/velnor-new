// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;
use std::sync::Arc;

use super::contexts::{
    EVENT_DIRECTORY, exported_variables, github_context, object, run_defaults, runner_context,
    secrets_context, service_variables, set_pair, string, utf8, variable, with_action, write_event,
};
use super::host_env::host_env;
use super::tracking::Tracking;
use super::{ExecError, JobFacts, RunOptions, SHARED_DIR_MODE, StepResult};
use super::{evaluate, private};
use crate::context_value::{ContextValue, ordinal_ignore_case_eq};
use crate::expr::{ExprEnv, JobStatus, RootContext};
use crate::job_message::{ActionReferenceType, ActionStep, AgentJobRequestMessage};
use crate::job_path::JobRoots;

fn put(env: &mut ExprEnv, root: RootContext, value: &ContextValue) -> Result<(), ExecError> {
    env.set_context(root, value)
        .map_err(|error| ExecError::Invalid(format!("{error:#}")))
}
const CACHE_MODE_VARIABLE: &str = "actions_cache_mode";

#[derive(Debug, Clone)]
pub(super) struct StepEntry {
    pub(super) outcome: StepResult,
    pub(super) conclusion: StepResult,
    pub(super) outputs: Vec<(String, String)>,
}

#[derive(Debug)]
pub(super) struct JobContext {
    base: ExprEnv,
    facts: JobFacts,
    github: ContextValue,
    runner: ContextValue,
    event_path: PathBuf,
    host: Vec<(String, String)>,
    tracking: Option<Tracking>,
    runtime: Vec<(String, String)>,
    service: Vec<(String, String)>,
    env: Vec<(String, String)>,
    defaults: Vec<(String, String)>,
    path_prepend: Vec<String>,
    steps: Vec<(String, StepEntry)>,
    roots: Arc<JobRoots>,
}

impl JobContext {
    pub(super) async fn new(
        message: &AgentJobRequestMessage,
        options: &RunOptions,
    ) -> Result<Self, ExecError> {
        for (name, path) in [
            ("workspace", &options.workspace),
            ("temp", &options.temp),
            ("tool_cache", &options.tool_cache),
        ] {
            utf8(name, path)?;
        }
        private::create_dir(&options.temp).await?;
        private::create_dir(&options.workspace).await?;
        private::create_dir_with_mode(&options.tool_cache, SHARED_DIR_MODE)
            .await
            .map_err(|source| {
                ExecError::io(format!("create {}", options.tool_cache.display()), source)
            })?;
        let roots = JobRoots::open(&options.workspace, &options.temp, &options.tool_cache)
            .map_err(|error| ExecError::Invalid(error.to_string()))?;
        let event_temp = roots
            .temp_dir()
            .map_err(|error| ExecError::Invalid(error.to_string()))?;
        let event_path = event_temp
            .control_shown()
            .join(EVENT_DIRECTORY)
            .join("event.json");
        let roots = Arc::new(roots);
        let contexts = message
            .materialize_context_values_ordered()
            .map_err(|error| ExecError::Invalid(format!("{error:#}")))?
            .into_inner();
        let lookup = |name: &str| {
            contexts
                .iter()
                .rfind(|(key, _)| ordinal_ignore_case_eq(key, name))
                .map(|(_, value)| value)
        };
        let github = github_context(message, lookup("github"), options, &event_path)?;
        let runner = runner_context(message, options)?;
        let mut base = ExprEnv::new(options.workspace.clone());
        put(&mut base, RootContext::Github, &github)?;
        put(&mut base, RootContext::Runner, &runner)?;
        put(&mut base, RootContext::Secrets, &secrets_context(message))?;
        for (name, root) in [
            ("needs", RootContext::Needs),
            ("inputs", RootContext::Inputs),
            ("vars", RootContext::Vars),
        ] {
            if let Some(value) = lookup(name) {
                put(&mut base, root, value)?;
            }
        }
        let mut env = Vec::new();
        for token in &message.environment_variables {
            for (name, value) in evaluate::mapping(token, &base).await? {
                set_pair(&mut env, &name, &value);
            }
            put(&mut base, RootContext::Env, &object(&env, true))?;
        }
        let defaults = run_defaults(message, &base).await?;
        let tracking = Tracking::for_job(message);
        let cache_mode = variable(message, CACHE_MODE_VARIABLE).filter(|mode| !mode.is_empty());
        let facts = JobFacts::new(&github, cache_mode);
        Ok(Self {
            host: host_env(tracking.as_ref()),
            tracking,
            runtime: exported_variables(&github, &runner),
            facts,
            service: service_variables(message),
            github,
            runner,
            event_path,
            base,
            env,
            defaults,
            path_prepend: Vec::new(),
            steps: Vec::new(),
            roots,
        })
    }

    pub(super) fn roots(&self) -> Arc<JobRoots> {
        Arc::clone(&self.roots)
    }

    pub(super) fn held_control(&self) -> Option<Arc<crate::job_path::ControlDir>> {
        self.roots.held_control()
    }

    pub(super) fn tracking(&self) -> Option<Tracking> {
        self.tracking.clone()
    }

    fn step_github(&self, step: &ActionStep) -> ContextValue {
        let repository = step
            .reference
            .as_ref()
            .filter(|reference| {
                reference.kind == ActionReferenceType::Repository
                    && !reference
                        .repository_type
                        .as_deref()
                        .is_some_and(|kind| kind.eq_ignore_ascii_case("self"))
            })
            .and_then(|reference| {
                Some((
                    reference.name.as_deref()?,
                    reference.git_ref.as_deref().unwrap_or_default(),
                ))
            });
        with_action(
            &self.github,
            step.name.as_deref().unwrap_or_default(),
            repository,
        )
    }

    pub(super) fn admission_env(&self, step: &ActionStep) -> Result<ExprEnv, ExecError> {
        let mut env = self.base.clone();
        put(&mut env, RootContext::Github, &self.step_github(step))?;
        Ok(env)
    }

    pub(super) fn begin_step(&mut self, step: &ActionStep) -> Result<(), ExecError> {
        self.github = self.step_github(step);
        put(&mut self.base, RootContext::Github, &self.github)?;
        self.runtime = exported_variables(&self.github, &self.runner);
        let temp = self.roots.temp_dir()?;
        write_event(&temp, &self.event_path, &self.github)
    }

    pub(super) fn facts(&self) -> &JobFacts {
        &self.facts
    }

    pub(super) fn base_env(&self) -> ExprEnv {
        self.base.clone()
    }

    pub(super) fn expr_env(
        &self,
        status: JobStatus,
        step_env: &[(String, String)],
    ) -> Result<ExprEnv, ExecError> {
        let mut env = self.base.clone();
        env.status = status;
        let mut merged = self.env.clone();
        for (name, value) in step_env {
            set_pair(&mut merged, name, value);
        }
        put(&mut env, RootContext::Env, &object(&merged, true))?;
        put(&mut env, RootContext::Steps, &self.steps_value())?;
        Ok(env)
    }

    fn steps_value(&self) -> ContextValue {
        ContextValue::Object {
            case_sensitive: false,
            entries: self
                .steps
                .iter()
                .map(|(id, entry)| {
                    let fields = vec![
                        ("outputs".to_owned(), object(&entry.outputs, false)),
                        ("outcome".to_owned(), string(entry.outcome.status_name())),
                        (
                            "conclusion".to_owned(),
                            string(entry.conclusion.status_name()),
                        ),
                    ];
                    (
                        id.clone(),
                        ContextValue::Object {
                            case_sensitive: false,
                            entries: fields,
                        },
                    )
                })
                .collect(),
        }
    }

    pub(super) fn default_run(&self, name: &str) -> Option<&str> {
        self.defaults
            .iter()
            .find(|(known, _)| known.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    pub(super) fn process_env(
        &self,
        step_env: &[(String, String)],
        file_variables: &[(&'static str, String)],
    ) -> Vec<(String, String)> {
        let mut env = self.host.clone();
        for (name, value) in self
            .env
            .iter()
            .chain(step_env)
            .chain(&self.runtime)
            .chain(&self.service)
        {
            set_pair(&mut env, name, value);
        }
        for (name, value) in file_variables {
            set_pair(&mut env, name, value);
        }
        if !env.iter().any(|(name, _)| name == "CI") {
            set_pair(&mut env, "CI", "true");
        }
        set_pair(
            &mut env,
            "GIT_CONFIG_PARAMETERS",
            "'core.fsmonitor=false' 'gc.auto=0' 'maintenance.auto=false'",
        );
        if !self.path_prepend.is_empty() {
            let base = env
                .iter()
                .find(|(name, _)| name == "PATH")
                .map(|(_, value)| value.clone());
            let mut entries = self.path_prepend.clone();
            entries.extend(base);
            set_pair(&mut env, "PATH", &entries.join(":"));
        }
        env
    }

    pub(super) fn merge_step_outputs(&mut self, id: &str, outputs: &[(String, String)]) {
        if let Some((_, entry)) = self
            .steps
            .iter_mut()
            .find(|(key, _)| ordinal_ignore_case_eq(key, id))
        {
            for (name, value) in outputs {
                super::contexts::set_output(&mut entry.outputs, name, value);
            }
        }
    }

    pub(super) fn record_step(&mut self, id: &str, entry: StepEntry) {
        self.steps
            .retain(|(known, _)| !ordinal_ignore_case_eq(known, id));
        self.steps.push((id.to_owned(), entry));
    }

    pub(super) fn apply_env(&mut self, writes: &[(String, String)]) {
        for (name, value) in writes {
            set_pair(&mut self.env, name, value);
        }
    }

    pub(super) fn prepend_path(&mut self, entries: &[String]) {
        for entry in entries {
            self.path_prepend.retain(|known| known != entry);
            self.path_prepend.insert(0, entry.clone());
        }
    }
}
