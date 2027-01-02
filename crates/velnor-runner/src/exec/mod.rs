// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

mod adapter;
mod cancel;
mod commands;
mod context;
mod contexts;
mod declared;
mod encode;
pub(crate) mod env_files;
mod env_parse;
mod evaluate;
mod execute;
mod facts;
mod host_env;
mod inputs;
mod issues;
mod job;
mod lines;
mod mask;
mod output;
mod preflight;
pub(crate) mod private;
mod shell;
mod sink;
mod spawn;
mod step;
mod step_context;
mod step_info;
mod timeout;
mod token;
mod tool_cache;
mod tracking;

use std::collections::BTreeMap;
use std::path::PathBuf;

pub(crate) use adapter::Stuck;
pub use adapter::{
    ActionId, ActionState, AdapterRegistry, BuiltinAction, CANCEL_GRACE, PostFuture, StepFuture,
};
pub use cancel::JobCancel;
pub use declared::{DeclaredInputs, InputValue, UnknownInputs};
pub use facts::JobFacts;
pub use inputs::Inputs;
pub use job::run_job;
pub(crate) use private::append;
pub use sink::{LogSink, StdoutSink};
pub(crate) use spawn::ExecSpec;
pub(crate) use step_context::ProcessOutcome;
pub use step_context::{ResultsScope, StepContext};
pub use tool_cache::{TOOL_CACHE_VARIABLES, tool_cache_from_env};

use crate::expr::ExprError;
use crate::protocol::RunnerOs;

pub(crate) const SHARED_DIR_MODE: u32 = 0o755;

#[derive(Debug, Clone)]
pub struct RunOptions {
    pub workspace: PathBuf,
    pub temp: PathBuf,
    pub tool_cache: PathBuf,
    pub runner_name: String,
    pub os: RunnerOs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepResult {
    Succeeded,
    Failed,
    Skipped,
    Cancelled,
}

impl StepResult {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Succeeded => "succeeded",
            Self::Failed => "failed",
            Self::Skipped => "skipped",
            Self::Cancelled => "cancelled",
        }
    }

    pub(crate) fn status_name(self) -> &'static str {
        match self {
            Self::Succeeded => "success",
            Self::Failed => "failure",
            Self::Skipped => "skipped",
            Self::Cancelled => "cancelled",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobResult {
    Succeeded,
    Failed,
    Cancelled,
}

impl JobResult {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Succeeded => "succeeded",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }
}

#[derive(Debug, Clone)]
pub struct StepRecord {
    pub number: u32,
    pub context_id: Option<String>,
    pub name: String,
    pub outcome: StepResult,
    pub conclusion: StepResult,
    pub summary_path: Option<PathBuf>,
    pub summary: Option<Vec<u8>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnnotationLevel {
    Notice,
    Warning,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Annotation {
    pub level: AnnotationLevel,
    pub message: String,
    pub title: Option<String>,
    pub file: Option<String>,
    pub line: Option<u32>,
    pub end_line: Option<u32>,
    pub column: Option<u32>,
    pub end_column: Option<u32>,
    pub step: Option<u32>,
}

impl Annotation {
    pub(crate) fn new(level: AnnotationLevel, message: impl Into<String>) -> Self {
        Self {
            level,
            message: message.into(),
            title: None,
            file: None,
            line: None,
            end_line: None,
            column: None,
            end_column: None,
            step: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct JobRun {
    pub result: JobResult,
    pub steps: Vec<StepRecord>,
    pub outputs: BTreeMap<String, String>,
    pub environment_url: Option<String>,
    pub annotations: Vec<Annotation>,
    pub(crate) control: Option<std::sync::Arc<crate::job_path::ControlDir>>,
}

#[derive(Debug, thiserror::Error)]
pub enum ExecError {
    #[error("{context}: {source}")]
    Io {
        context: String,
        #[source]
        source: std::io::Error,
    },
    #[error(transparent)]
    Expression(#[from] ExprError),
    #[error("{0}")]
    FileCommand(String),
    #[error("unsupported: {0}")]
    Unsupported(String),
    #[error("{0}")]
    Invalid(String),
    #[error("the step was cancelled")]
    Cancelled,
}

impl ExecError {
    pub(crate) fn io(context: impl Into<String>, source: std::io::Error) -> Self {
        Self::Io {
            context: context.into(),
            source,
        }
    }
}

impl From<crate::job_path::PathError> for ExecError {
    fn from(error: crate::job_path::PathError) -> Self {
        Self::Invalid(error.to_string())
    }
}
