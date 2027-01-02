// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::BoxFuture;

use super::cancel::{Groups, KILL_GRACE};
pub(crate) use super::contexts::Stuck;
use super::declared::DeclaredInputs;
use super::output::Output;
use super::step_context::{ResultsScope, StepContext};
use super::timeout::{Timeout, expired, interrupted, stop_result};
use super::{AnnotationLevel, ExecError, Inputs, JobCancel, JobFacts, StepResult};
use crate::job_path::JobRoots;

pub const CANCEL_GRACE: Duration = Duration::from_secs(KILL_GRACE.as_secs() + 1);
const CANCEL_GRACE_ENV: &str = "VELNOR_CANCEL_GRACE_MS";

fn cancel_grace() -> Duration {
    if cfg!(feature = "test-support") {
        std::env::var(CANCEL_GRACE_ENV)
            .ok()
            .and_then(|text| text.parse::<u64>().ok())
            .map_or(CANCEL_GRACE, Duration::from_millis)
    } else {
        CANCEL_GRACE
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionId {
    SetupVelnor,
    Checkout,
    CacheRestore,
    CacheSave,
    CacheCombined,
    MiseAction,
    UploadArtifact,
    DownloadArtifact,
    DockerSetupBuildx,
    DockerLogin,
    DockerBuildPush,
    GithubScriptRuntimeEnv,
    CreateGithubAppToken,
    SetupBun,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ActionState(pub BTreeMap<String, String>);

pub type StepFuture<'a> = BoxFuture<'a, Result<(StepResult, Option<ActionState>), ExecError>>;

pub type PostFuture<'a> = BoxFuture<'a, Result<StepResult, ExecError>>;

pub trait BuiltinAction: Send + Sync {
    fn id(&self) -> ActionId;

    fn handles(&self, reference: &str) -> bool;

    fn problem(&self, _reference: &str, _inputs: &DeclaredInputs) -> Option<String> {
        None
    }

    fn unsupported_input(
        &self,
        _reference: &str,
        _name: &str,
        _value: Option<&str>,
    ) -> Option<String> {
        None
    }

    fn run<'a>(&'a self, ctx: &'a mut StepContext<'_>) -> StepFuture<'a>;

    fn post_run<'a>(
        &'a self,
        _ctx: &'a mut StepContext<'_>,
        _state: ActionState,
    ) -> PostFuture<'a> {
        Box::pin(async { Ok(StepResult::Succeeded) })
    }
}

#[derive(Default)]
pub struct AdapterRegistry {
    adapters: Vec<Box<dyn BuiltinAction>>,
}

impl std::fmt::Debug for AdapterRegistry {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("AdapterRegistry")
            .field("adapters", &self.adapters.len())
            .finish()
    }
}

impl AdapterRegistry {
    #[must_use]
    pub fn empty() -> Self {
        Self::default()
    }

    pub fn register(&mut self, adapter: Box<dyn BuiltinAction>) {
        self.adapters.push(adapter);
    }

    #[must_use]
    pub fn find(&self, reference: &str) -> Option<&dyn BuiltinAction> {
        self.adapters
            .iter()
            .find(|adapter| adapter.handles(reference))
            .map(AsRef::as_ref)
    }

    #[must_use]
    pub fn by_id(&self, id: ActionId) -> Option<&dyn BuiltinAction> {
        self.adapters
            .iter()
            .find(|adapter| adapter.id() == id)
            .map(AsRef::as_ref)
    }
}

pub(super) struct AdapterCall<'a> {
    pub(super) reference: String,
    pub(super) inputs: Inputs,
    pub(super) env: BTreeMap<String, String>,
    pub(super) job: &'a JobFacts,
    pub(super) workspace: &'a Path,
    pub(super) temp: &'a Path,
    pub(super) roots: Arc<JobRoots>,
    pub(super) github_token: Option<String>,
    pub(super) cancel: Option<JobCancel>,
    pub(super) timeout: Option<Timeout>,
    pub(super) groups: &'a Groups,
    pub(super) results: Option<ResultsScope>,
    pub(super) stuck: Stuck,
}

fn inner<'a>(out: &'a mut Output<'_>) -> Output<'a> {
    Output {
        number: out.number,
        sink: &mut *out.sink,
        masker: &mut *out.masker,
        issues: &mut *out.issues,
    }
}

pub(super) async fn invoke(
    adapter: &dyn BuiltinAction,
    call: AdapterCall<'_>,
    out: &mut Output<'_>,
) -> Result<(StepResult, Vec<(String, String)>, Option<ActionState>), ExecError> {
    let step_cancel = JobCancel::new();
    let cancel = call.cancel.clone();
    let timeout = call.timeout;
    let mut inner = inner(out);
    let mut context = StepContext {
        reference: call.reference,
        inputs: call.inputs,
        env: call.env,
        job: call.job,
        workspace: call.workspace,
        temp: call.temp,
        roots: call.roots,
        github_token: call.github_token,
        cancel: Some(step_cancel.clone()),
        results: call.results,
        stuck: call.stuck,
        outputs: Vec::new(),
        groups: call.groups,
        out: &mut inner,
    };
    let mut interrupted_in_flight = false;
    let mut deferred_state = None;
    let finished = {
        let running = adapter.run(&mut context);
        tokio::pin!(running);
        tokio::select! {
            biased;
            result = &mut running => Some(result),
            () = interrupted(cancel.as_ref(), timeout) => {
                interrupted_in_flight = true;
                step_cancel.cancel();
                if let Ok(Ok((_, state))) =
                    tokio::time::timeout(cancel_grace(), &mut running).await
                {
                    deferred_state = state;
                }
                None
            }
        }
    };
    let outputs = std::mem::take(&mut context.outputs);
    drop(context);
    if interrupted_in_flight {
        return Ok((stop_result(cancel.as_ref()), outputs, deferred_state));
    }
    match finished {
        Some(Ok((result, state))) => Ok((result, outputs, state)),
        Some(Err(error)) => {
            out.message(&error.to_string());
            out.annotate(AnnotationLevel::Error, error.to_string());
            Ok((StepResult::Failed, outputs, None))
        }
        None => Ok((stop_result(cancel.as_ref()), outputs, deferred_state)),
    }
}

const POST_TIMEOUT_MINUTES: f64 = 5.0;
#[cfg(feature = "test-support")]
const POST_TIMEOUT_ENV: &str = "VELNOR_POST_TIMEOUT_MS";

pub(super) fn post_timeout() -> Option<Timeout> {
    #[cfg(feature = "test-support")]
    if let Some(millis) = std::env::var(POST_TIMEOUT_ENV)
        .ok()
        .and_then(|text| text.parse::<f64>().ok())
        .filter(|millis| millis.is_finite() && *millis > 0.0)
    {
        return Timeout::start(Some(millis / 60_000.0));
    }
    Timeout::start(Some(POST_TIMEOUT_MINUTES))
}

pub(super) async fn invoke_post(
    adapter: &dyn BuiltinAction,
    call: AdapterCall<'_>,
    state: ActionState,
    out: &mut Output<'_>,
) -> (StepResult, Vec<(String, String)>) {
    let post_cancel = JobCancel::new();
    let timeout = call.timeout;
    let stuck = call.stuck.clone();
    let mut inner = inner(out);
    let mut context = StepContext {
        reference: call.reference,
        inputs: call.inputs,
        env: call.env,
        job: call.job,
        workspace: call.workspace,
        temp: call.temp,
        roots: call.roots,
        github_token: call.github_token,
        cancel: Some(post_cancel.clone()),
        results: call.results,
        stuck: call.stuck,
        outputs: Vec::new(),
        groups: call.groups,
        out: &mut inner,
    };
    let finished = {
        let running = adapter.post_run(&mut context, state);
        tokio::pin!(running);
        tokio::select! {
            biased;
            result = &mut running => Some(result),
            () = expired(timeout) => {
                post_cancel.cancel();
                stuck.set();
                let _ = tokio::time::timeout(cancel_grace(), &mut running).await;
                None
            }
        }
    };
    let outputs = std::mem::take(&mut context.outputs);
    drop(context);
    match finished {
        Some(Ok(result)) => (result, outputs),
        Some(Err(error)) => {
            out.message(&error.to_string());
            out.annotate(AnnotationLevel::Error, error.to_string());
            (StepResult::Failed, outputs)
        }
        None => (StepResult::Failed, outputs),
    }
}
