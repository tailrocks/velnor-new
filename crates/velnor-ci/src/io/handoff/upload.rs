// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs::File;
use std::io::{Seek, SeekFrom};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::{Value, json};

use crate::error::CiError;
use crate::handoff::{blob_refusal, rfc3339_utc};
use crate::io::artifact_api::{READ_TIMEOUT, TRANSFER_TIMEOUT, harness_divisor};

const SERVICE: &str = "twirp/github.actions.results.api.v1.ArtifactService";
const SCOPE_PREFIX: &str = "Actions.Results:";
const ATTEMPTS: u32 = 3;
const NO_PROGRESS: Duration = READ_TIMEOUT;
const RETENTION_SECONDS: i64 = 86_400;

pub(super) struct Uploader {
    agent: ureq::Agent,
    base: String,
    token: String,
    run: String,
    job: String,
}

impl std::fmt::Debug for Uploader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Uploader")
            .field("base", &self.base)
            .finish_non_exhaustive()
    }
}

fn backend_ids(token: &str) -> Result<(String, String), CiError> {
    let bad = || CiError::new("ACTIONS_RUNTIME_TOKEN does not name a workflow run and job");
    let payload = token.split('.').nth(1).ok_or_else(bad)?;
    let bytes = URL_SAFE_NO_PAD.decode(payload).map_err(|_| bad())?;
    let claims: Value = serde_json::from_slice(&bytes).map_err(|_| bad())?;
    let scopes = claims.get("scp").and_then(Value::as_str).ok_or_else(bad)?;
    scopes
        .split(' ')
        .find_map(|scope| scope.strip_prefix(SCOPE_PREFIX))
        .and_then(|ids| ids.split_once(':'))
        .map(|(run, job)| (run.to_owned(), job.to_owned()))
        .ok_or_else(bad)
}

impl Uploader {
    pub(super) fn from_env() -> Result<Self, CiError> {
        let base = super::required("ACTIONS_RESULTS_URL")?;
        if !crate::io::http::trusted_api(&base) {
            return Err(CiError::new("ACTIONS_RESULTS_URL is not an https URL"));
        }
        let token = super::required("ACTIONS_RUNTIME_TOKEN")?;
        let (run, job) = backend_ids(&token)?;
        let no_progress = NO_PROGRESS / harness_divisor();
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(TRANSFER_TIMEOUT / harness_divisor()))
            .timeout_connect(Some(no_progress))
            .timeout_per_write(Some(no_progress))
            .timeout_per_read(Some(no_progress))
            .timeout_recv_response(Some(no_progress))
            .http_status_as_error(false)
            .tls_config(
                ureq::tls::TlsConfig::builder()
                    .root_certs(crate::trusted_roots::configured_roots())
                    .build(),
            )
            .build()
            .into();
        Ok(Self {
            agent,
            base: base.trim_end_matches('/').to_owned(),
            token,
            run,
            job,
        })
    }

    fn call(&self, method: &str, mut body: Value) -> Result<Value, CiError> {
        if let Some(fields) = body.as_object_mut() {
            fields.insert("workflow_run_backend_id".into(), json!(self.run));
            fields.insert("workflow_job_run_backend_id".into(), json!(self.job));
        }
        let url = format!("{}/{SERVICE}/{method}", self.base);
        retrying(method, || {
            let mut response = self
                .agent
                .post(&url)
                .header("Authorization", format!("Bearer {}", self.token))
                .header("Content-Type", "application/json")
                .send(body.to_string())
                .map_err(|e| Attempt::Transient(e.to_string()))?;
            let status = response.status().as_u16();
            let text = response
                .body_mut()
                .read_to_string()
                .map_err(|e| Attempt::Transient(e.to_string()))?;
            match status {
                200..=299 => serde_json::from_str(&text)
                    .map_err(|e| Attempt::Fatal(format!("the reply is not JSON: {e}"))),
                429 | 500..=599 => Err(Attempt::Transient(format!("status {status}"))),
                _ => Err(Attempt::Fatal(format!(
                    "status {status}: {}",
                    crate::escape::inert(&text)
                ))),
            }
        })
    }

    pub(super) fn upload(&self, name: &str, archive: &mut File, now: i64) -> Result<u64, CiError> {
        let size = archive
            .metadata()
            .map_err(|e| CiError::new(format!("cannot size the archive: {e}")))?
            .len();
        if let Some(refusal) = blob_refusal(size) {
            return Err(CiError::new(refusal));
        }
        let created = self.call(
            "CreateArtifact",
            json!({
                "name": name,
                "version": 4,
                "mime_type": "application/zip",
                "expires_at": rfc3339_utc(now + RETENTION_SECONDS),
            }),
        )?;
        let url = created
            .get("signed_upload_url")
            .and_then(Value::as_str)
            .filter(|_| created.get("ok").and_then(Value::as_bool) == Some(true))
            .ok_or_else(|| {
                CiError::new("CreateArtifact: the backend did not accept the artifact")
            })?;
        self.put(url, archive)?;
        archive
            .seek(SeekFrom::Start(0))
            .map_err(|e| CiError::new(format!("cannot rewind the archive: {e}")))?;
        let digest = super::bundle::sha256_reader(&*archive)
            .map_err(|e| CiError::new(format!("cannot hash the archive: {e}")))?;
        let finalized = self.call(
            "FinalizeArtifact",
            json!({ "name": name, "size": size.to_string(), "hash": format!("sha256:{digest}") }),
        )?;
        let id = finalized.get("artifact_id").and_then(|id| {
            id.as_u64()
                .or_else(|| id.as_str().and_then(|text| text.parse().ok()))
        });
        match (finalized.get("ok").and_then(Value::as_bool), id) {
            (Some(true), Some(id)) if id != 0 => Ok(id),
            _ => Err(CiError::new(
                "FinalizeArtifact: the backend did not accept the artifact",
            )),
        }
    }

    fn put(&self, url: &str, archive: &mut File) -> Result<(), CiError> {
        retrying("the blob upload", || {
            archive
                .seek(SeekFrom::Start(0))
                .map_err(|e| Attempt::Fatal(e.to_string()))?;
            let response = self
                .agent
                .put(url)
                .header("x-ms-blob-type", "BlockBlob")
                .header("Content-Type", "application/zip")
                .send(&*archive)
                .map_err(|e| Attempt::Transient(e.to_string()))?;
            match response.status().as_u16() {
                201 => Ok(()),
                429 | 500..=599 => Err(Attempt::Transient("a server error".to_owned())),
                status => Err(Attempt::Fatal(format!("status {status}"))),
            }
        })
    }
}

enum Attempt {
    Transient(String),
    Fatal(String),
}

fn retrying<T>(what: &str, mut once: impl FnMut() -> Result<T, Attempt>) -> Result<T, CiError> {
    let mut attempt = 1;
    loop {
        match once() {
            Ok(value) => return Ok(value),
            Err(Attempt::Transient(why)) if attempt < ATTEMPTS => {
                eprintln!(
                    "{}",
                    crate::escape::stderr_line(&format!("{what}: {why}, trying again"))
                );
                std::thread::sleep(Duration::from_secs(u64::from(attempt)) / harness_divisor());
                attempt += 1;
            }
            Err(Attempt::Transient(why) | Attempt::Fatal(why)) => {
                return Err(CiError::new(format!(
                    "{what} failed after {attempt} attempts: {why}"
                )));
            }
        }
    }
}
