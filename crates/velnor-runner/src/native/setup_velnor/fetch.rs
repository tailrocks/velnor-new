// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs::File;
use std::io::{Seek as _, SeekFrom};
use std::path::Path;
use std::time::Duration;

use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt as _;
use uuid::Uuid;

use super::inputs::MAX_BYTES;
use crate::exec::JobCancel;

const RELEASES: &str = "https://github.com/tailrocks/velnor-new/releases/download";
#[cfg(feature = "test-support")]
const BASE_URL_VARIABLE: &str = "VELNOR_TEST_VELNOR_CI_BASE_URL";
const MAX_REDIRECTS: usize = 5;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
const TOTAL_TIMEOUT: Duration = Duration::from_secs(600);

#[cfg(feature = "test-support")]
pub(super) fn base_url() -> (String, bool) {
    match std::env::var(BASE_URL_VARIABLE)
        .ok()
        .filter(|value| !value.is_empty())
    {
        Some(base) => (base, true),
        None => (RELEASES.to_owned(), false),
    }
}

#[cfg(not(feature = "test-support"))]
pub(super) fn base_url() -> (String, bool) {
    (RELEASES.to_owned(), false)
}

pub(super) struct Downloader<'a> {
    pub(super) version: &'a str,
    pub(super) archive: &'a str,
    pub(super) expected: &'a str,
    pub(super) staging: &'a Path,
    pub(super) cancel: Option<JobCancel>,
}

fn client(allow_http: bool) -> Result<reqwest::Client, String> {
    let mut builder = reqwest::Client::builder().https_only(!allow_http);
    if allow_http {
        builder = builder.no_proxy();
    }
    builder
        .redirect(reqwest::redirect::Policy::limited(MAX_REDIRECTS))
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(TOTAL_TIMEOUT)
        .build()
        .map_err(|error| format!("build the download client: {error}"))
}

async fn receive(
    response: reqwest::Response,
    target: &Path,
    label: &str,
    cancel: Option<&JobCancel>,
) -> Result<Result<(File, String), String>, String> {
    let opened = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(target)
        .map_err(|error| format!("create {}: {error}", target.display()))?;
    let _ = std::fs::remove_file(target);
    let mut file = tokio::fs::File::from_std(opened);
    let mut hasher = Sha256::new();
    let mut received = 0_u64;
    let mut body = response;
    loop {
        let next = tokio::select! {
            biased;
            () = cancel_wait(cancel) => return Err("the step was cancelled".to_owned()),
            chunk = body.chunk() => chunk.map_err(|error| format!("read the download: {error}"))?,
        };
        let Some(chunk) = next else {
            break;
        };
        received += u64::try_from(chunk.len()).unwrap_or(u64::MAX);
        if received > MAX_BYTES {
            return Err(format!(
                "the {label} download is larger than {MAX_BYTES} bytes"
            ));
        }
        hasher.update(&chunk);
        file.write_all(&chunk)
            .await
            .map_err(|error| format!("write {}: {error}", target.display()))?;
    }
    file.flush()
        .await
        .map_err(|error| format!("write {}: {error}", target.display()))?;
    if received == 0 {
        return Ok(Err("no bytes received".to_owned()));
    }
    let mut file = file.into_std().await;
    file.seek(SeekFrom::Start(0))
        .map_err(|error| format!("rewind the download: {error}"))?;
    Ok(Ok((file, super::archive::hex(&hasher.finalize()))))
}

async fn cancel_wait(cancel: Option<&JobCancel>) {
    match cancel {
        Some(cancel) => cancel.cancelled().await,
        None => std::future::pending().await,
    }
}

fn already_cancelled(cancel: Option<&JobCancel>) -> bool {
    cancel.is_some_and(JobCancel::is_cancelled)
}

pub(super) async fn download(
    downloader: &Downloader<'_>,
    mut record: impl FnMut(&str),
) -> Result<File, String> {
    let (base, allow_http) = base_url();
    let client = client(allow_http)?;
    let host = base
        .split_once("://")
        .map_or(base.as_str(), |(_, rest)| rest)
        .split('/')
        .next()
        .unwrap_or_default();
    let mut failures = Vec::new();
    for tag in [
        format!("tools-v{}", downloader.version),
        format!("rust-ci-v{}", downloader.version),
    ] {
        if already_cancelled(downloader.cancel.as_ref()) {
            return Err("the step was cancelled".to_owned());
        }
        let url = format!("{base}/{tag}/{}", downloader.archive);
        record(&format!("Downloading {url}"));
        let target = downloader
            .staging
            .join(format!(".download-{}", Uuid::new_v4().simple()));
        let fetched = tokio::select! {
            biased;
            () = cancel_wait(downloader.cancel.as_ref()) => return Err("the step was cancelled".to_owned()),
            result = client.get(&url).send() => result,
        };
        let (file, digest) = match fetched {
            Ok(response) => match response.error_for_status() {
                Ok(response) => match receive(
                    response,
                    &target,
                    downloader.archive,
                    downloader.cancel.as_ref(),
                )
                .await
                {
                    Ok(Ok(pair)) => pair,
                    Ok(Err(reason)) => {
                        failures.push(format!("{tag} from {host}: {reason}"));
                        continue;
                    }
                    Err(error) => return Err(error),
                },
                Err(error) => {
                    failures.push(format!("{tag} from {host}: {error}"));
                    continue;
                }
            },
            Err(error) => {
                failures.push(format!("{tag} from {host}: {error}"));
                continue;
            }
        };
        if digest == downloader.expected {
            return Ok(file);
        }
        drop(file);
        if already_cancelled(downloader.cancel.as_ref()) {
            return Err("the step was cancelled".to_owned());
        }
        record(&format!(
            "::warning title=setup-velnor::download attempt of {} for velnor-ci {} does not match the SHA-256 {}",
            downloader.archive, downloader.version, downloader.expected
        ));
        failures.push(format!("{tag} from {host}: received {digest}"));
    }
    Err(format!(
        "downloading {} for velnor-ci {} failed: {}",
        downloader.archive,
        downloader.version,
        failures.join("; ")
    ))
}
