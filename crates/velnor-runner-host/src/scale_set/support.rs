// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::Instant;

use super::{EnsureError, EnsuredSet, GITHUB_API, ensured_from_record, observed_scale_set};
use crate::{
    config::{RepositoryConnection, ScaleSetSelector, VerifiedRepository},
    error::HostError,
    https::HttpsTransport,
    journal::{
        ConnectionJournal, CreatedScaleSetResponse, ScaleSetCreateClaim, ScaleSetCreateNoEffect,
        ScaleSetCreateRequest,
    },
};
use velnor_runner_github::{
    AdminConnectionCall, CreateLabel, Exchange, Method, RegistrationTokenCall, RunnerGroup,
    ScaleSetById, ScaleSetByName, ScaleSetCreate, ScaleSetFound, ScaleSetView, SessionError,
    SessionRequest, Transport, TransportFail, WireError, admin_connection, create_runner_scale_set,
    get_runner_scale_set, get_runner_scale_set_by_id, registration_token,
    workflow_run::{
        RepositoryTarget, VerifiedRepositoryScope, WorkflowRunError, get_repository_scope,
    },
};

pub(super) fn open_admin(
    pat: &str,
    scope: &impl VerifiedRepository,
    binding: &RepositoryConnection,
    deadline: Option<Instant>,
) -> Result<(Recording, velnor_runner_github::AdminConnection), EnsureError> {
    let target = binding.registration_target().map_err(map_host)?;
    if !binding.matches_scope(scope) {
        return Err(EnsureError::Rejected);
    }
    let mut transport =
        Recording::new(HttpsTransport::until(GITHUB_API, deadline).map_err(map_host)?);
    let registration = registration_token(
        &mut transport,
        &RegistrationTokenCall {
            scope: target.scope(),
            pat,
        },
    )
    .map_err(|err| map_session(err, &transport))?;
    let config_url = target.config_url();
    let admin = admin_connection(
        &mut transport,
        &AdminConnectionCall {
            config_url: &config_url,
            registration_token: registration.expose(),
        },
    )
    .map_err(|err| map_session(err, &transport))?;
    transport
        .inner
        .set_base(admin.expose_url())
        .map_err(map_host)?;
    Ok((transport, admin))
}

pub(super) fn revalidate_repository_scope(
    pat: &str,
    expected: &VerifiedRepositoryScope,
) -> Result<(), EnsureError> {
    let mut transport = HttpsTransport::new(GITHUB_API).map_err(map_host)?;
    let current = get_repository_scope(
        &mut transport,
        RepositoryTarget {
            id: expected.id(),
            owner: expected.owner(),
            name: expected.name(),
            visibility: expected.visibility(),
        },
        pat,
    )
    .map_err(map_repository)?;
    if current == *expected {
        Ok(())
    } else {
        Err(EnsureError::Rejected)
    }
}

pub(super) fn map_repository(error: WorkflowRunError) -> EnsureError {
    match error {
        WorkflowRunError::InvalidRequest | WorkflowRunError::RepositoryMismatch => {
            EnsureError::Rejected
        }
        WorkflowRunError::VisibilityMismatch => EnsureError::VisibilityChanged,
        WorkflowRunError::Uncertain => EnsureError::Uncertain,
        WorkflowRunError::HttpStatus(403) => EnsureError::Forbidden,
        WorkflowRunError::Malformed | WorkflowRunError::ResponseTooLarge => EnsureError::Malformed,
        WorkflowRunError::HttpStatus(status) => EnsureError::Unexpected {
            status,
            step: "repository-identity",
        },
    }
}

pub(super) fn map_host(error: HostError) -> EnsureError {
    match error {
        HostError::Endpoint => EnsureError::Endpoint,
        HostError::Identity => EnsureError::Rejected,
        HostError::Journal => EnsureError::Unexpected {
            status: 0,
            step: "journal",
        },
        _ => EnsureError::Unexpected {
            status: 0,
            step: "endpoint",
        },
    }
}

pub(crate) fn map_session<T>(error: SessionError, transport: &Recording<T>) -> EnsureError {
    match error {
        SessionError::Uncertain => EnsureError::Uncertain,
        SessionError::Conflict => EnsureError::Conflict,
        SessionError::Wire(WireError::RegistrationRejected) => EnsureError::Rejected,
        SessionError::Wire(WireError::Forbidden) => EnsureError::Forbidden,
        SessionError::Wire(WireError::Malformed) => EnsureError::Malformed,
        SessionError::Wire(_) => EnsureError::Unexpected {
            status: transport.status,
            step: transport.step,
        },
    }
}

pub(crate) struct Recording<T = HttpsTransport> {
    pub(super) inner: T,
    pub(super) status: u16,
    step: &'static str,
    created_id: Option<i64>,
}

impl<T> Recording<T> {
    const fn new(inner: T) -> Self {
        Self {
            inner,
            status: 0,
            step: "registration-token",
            created_id: None,
        }
    }
}

impl<T: Transport> Transport for Recording<T> {
    fn exchange(&mut self, request: &SessionRequest) -> Result<Exchange, TransportFail> {
        self.step = step_for(&request.path);
        self.created_id = None;
        let exchange = self.inner.exchange(request)?;
        self.status = exchange.status;
        if request.method == Method::Post && self.step == "runnerscalesets" {
            self.created_id = (exchange.status == 200)
                .then(|| serde_json::from_slice::<serde_json::Value>(&exchange.body).ok())
                .flatten()
                .and_then(|body| body.get("id")?.as_i64());
        }
        Ok(exchange)
    }
}

fn step_for(path: &str) -> &'static str {
    if path.contains("registration-token") {
        "registration-token"
    } else if path.contains("runner-registration") {
        "runner-registration"
    } else if path.contains("acquirejobs") {
        "acquire"
    } else if path.contains("generatejitconfig") {
        "jit"
    } else if path.contains("runnergroups") {
        "runnergroups"
    } else {
        "runnerscalesets"
    }
}

pub(super) async fn create_connection_scale_set(
    ids: CreateIds<'_>,
    transport: &mut Recording,
    admin_token: &str,
    scoped: &ConnectionJournal,
    request: &ScaleSetCreateRequest,
    record: &crate::journal::ScaleSetCreateRecord,
) -> Result<EnsuredSet, EnsureError> {
    revalidate_repository_scope(ids.pat, ids.scope)?;
    create_and_verify(ids, transport, admin_token, scoped, request, record).await
}

pub(super) struct CreateIds<'a> {
    pub(super) pat: &'a str,
    pub(super) scope: &'a VerifiedRepositoryScope,
    pub(super) adopt_on_conflict: bool,
}

async fn create_and_verify<T: Transport>(
    ids: CreateIds<'_>,
    transport: &mut Recording<T>,
    admin_token: &str,
    scoped: &ConnectionJournal,
    request: &ScaleSetCreateRequest,
    record: &crate::journal::ScaleSetCreateRecord,
) -> Result<EnsuredSet, EnsureError> {
    let Some(claim) = scoped
        .claim_scale_set_create(record)
        .await
        .map_err(map_host)?
    else {
        return Err(EnsureError::Uncertain);
    };
    let labels = create_labels(request.selector_labels());
    let view = match create_runner_scale_set(
        transport,
        &ScaleSetCreate {
            name: request.selector_name(),
            runner_group_id: request.runner_group_id(),
            labels: &labels,
            admin_token,
        },
    ) {
        Ok(view) => view,
        Err(_error) if transport.status == 409 => {
            let no_effect = ScaleSetCreateNoEffect::from_http_status(409).map_err(map_host)?;
            scoped
                .record_scale_set_create_no_effect(claim, no_effect)
                .await
                .map_err(map_host)?;
            if !ids.adopt_on_conflict {
                return Err(EnsureError::Uncertain);
            }
            return adopt_scale_set_after_conflict(
                ids.pat,
                ids.scope,
                transport,
                admin_token,
                scoped,
                request,
            )
            .await;
        }
        Err(error) => return Err(settle_failed_create(scoped, claim, error, transport).await),
    };
    let reread = match reread_created_set(transport, admin_token, request, view.id) {
        Ok(reread) => reread,
        Err(error) => {
            scoped
                .mark_scale_set_create_uncertain(claim, Some(view.id))
                .await
                .map_err(map_host)?;
            return Err(error);
        }
    };
    let label_names = scale_set_label_names(&reread);
    let response = match CreatedScaleSetResponse::verified(
        request,
        reread.id,
        &reread.name,
        &label_names,
        reread.runner_setting.disable_update,
    ) {
        Ok(response) => response,
        Err(error) => {
            scoped
                .mark_scale_set_create_uncertain(claim, Some(reread.id))
                .await
                .map_err(map_host)?;
            return Err(map_host(error));
        }
    };
    let created = scoped
        .record_scale_set_created(claim, response)
        .await
        .map_err(map_host)?;
    ensured_from_record(&created)
}

async fn settle_failed_create<T>(
    scoped: &ConnectionJournal,
    claim: ScaleSetCreateClaim,
    error: SessionError,
    transport: &Recording<T>,
) -> EnsureError {
    let definite = (400..500).contains(&transport.status);
    let settled = if definite {
        scoped.release_rejected_scale_set_create(claim).await
    } else {
        scoped
            .mark_scale_set_create_uncertain(claim, transport.created_id)
            .await
    };
    match settled {
        Err(host) => map_host(host),
        Ok(_) if definite && transport.status == 403 => EnsureError::Forbidden,
        Ok(_) => map_session(error, transport),
    }
}

fn reread_created_set<T: Transport>(
    transport: &mut Recording<T>,
    admin_token: &str,
    request: &ScaleSetCreateRequest,
    created_id: i64,
) -> Result<ScaleSetView, EnsureError> {
    let reread = get_runner_scale_set_by_id(
        transport,
        &ScaleSetById {
            scale_set_id: created_id,
            name: request.selector_name(),
            expected_labels: request.selector_labels(),
            admin_token,
        },
    )
    .map_err(|error| map_session(error, transport))?;
    if reread.id == created_id {
        Ok(reread)
    } else {
        Err(EnsureError::Rejected)
    }
}

async fn adopt_scale_set_after_conflict<T: Transport>(
    pat: &str,
    scope: &VerifiedRepositoryScope,
    transport: &mut Recording<T>,
    admin_token: &str,
    scoped: &ConnectionJournal,
    request: &ScaleSetCreateRequest,
) -> Result<EnsuredSet, EnsureError> {
    let found = get_runner_scale_set(
        transport,
        &ScaleSetByName {
            runner_group_id: request.runner_group_id(),
            name: request.selector_name(),
            expected_labels: request.selector_labels(),
            admin_token,
        },
    )
    .map_err(|error| map_session(error, transport))?;
    let ScaleSetFound::Found(view) = found else {
        return Err(EnsureError::Uncertain);
    };
    revalidate_repository_scope(pat, scope)?;
    let observed = observed_scale_set(request, view)?;
    let adopted = scoped
        .adopt_scale_set(request, observed)
        .await
        .map_err(map_host)?;
    ensured_from_record(&adopted)
}

fn scale_set_label_names(view: &ScaleSetView) -> Vec<String> {
    view.labels.iter().map(|label| label.name.clone()).collect()
}

pub(super) fn selected_group_id(
    binding: &RepositoryConnection,
    groups: &[RunnerGroup],
) -> Result<i64, EnsureError> {
    binding
        .select_runner_group(groups)
        .map_err(|_| EnsureError::Rejected)
}

pub(super) fn selector_valid(selector: &ScaleSetSelector) -> bool {
    let labels = selector.labels();
    !selector.name().is_empty()
        && labels.len() >= 2
        && labels.first().is_some_and(|label| label == "velnor")
        && labels.get(1).is_some_and(|label| label == selector.name())
        && !labels.iter().any(|label| {
            label.is_empty() || label == "ubuntu-26.04" || label.chars().any(char::is_control)
        })
        && labels
            .iter()
            .enumerate()
            .all(|(index, label)| !labels[..index].iter().any(|prior| prior == label))
}

pub(crate) fn create_labels(labels: &[String]) -> Vec<CreateLabel> {
    labels
        .iter()
        .map(|name| CreateLabel {
            name: name.clone(),
            label_type: "System".to_owned(),
        })
        .collect()
}

#[cfg(test)]
mod tests;
