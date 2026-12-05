// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use anyhow::Result;
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use super::artifact_support::{Env, JOB_RUN, OLD_JOB, error_lines, run_job_env_within, zip_of};
use super::exec_support::{Ran, Scratch};
use super::fake_results::FakeResults;
use super::support::Reply;

const ATTEMPTS: usize = 5;
const GUARD: Duration = Duration::from_secs(20);

struct Blob {
    port: u16,
    arrivals: Arc<AtomicUsize>,
    task: tokio::task::JoinHandle<()>,
}

impl Blob {
    async fn start(zip: Vec<u8>, headers_after: Option<Duration>) -> Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let port = listener.local_addr()?.port();
        let arrivals = Arc::new(AtomicUsize::new(0));
        let seen = Arc::clone(&arrivals);
        let task = tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                seen.fetch_add(1, Ordering::SeqCst);
                let zip = zip.clone();
                tokio::spawn(async move {
                    let mut request = [0_u8; 4096];
                    let _ = stream.read(&mut request).await;
                    let Some(pause) = headers_after else {
                        std::future::pending::<()>().await;
                        return;
                    };
                    tokio::time::sleep(pause).await;
                    let head = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/zip\r\nContent-Length: {}\r\n\r\n",
                        zip.len()
                    );
                    let _ = stream.write_all(head.as_bytes()).await;
                    let _ = stream.write_all(&zip).await;
                    let _ = stream.flush().await;
                });
            }
        });
        Ok(Self {
            port,
            arrivals,
            task,
        })
    }

    fn arrivals(&self) -> usize {
        self.arrivals.load(Ordering::SeqCst)
    }
}

impl Drop for Blob {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn download_from(
    zip: Vec<u8>,
    headers_after: Option<Duration>,
    process: &[(&str, &str)],
) -> Result<(Scratch, Ran, Blob)> {
    let fake = FakeResults::start().await?;
    fake.seed("bundle", JOB_RUN, OLD_JOB, zip.clone())?;
    let blob = Blob::start(zip, headers_after).await?;
    fake.script(
        "GetSignedArtifactURL",
        vec![Reply::json(
            200,
            &json!({ "signed_url": format!("http://127.0.0.1:{}/blob?sig=x", blob.port) }),
        )],
    )?;
    let scratch = Scratch::new()?;
    let ran = run_job_env_within(
        &scratch,
        "artifact_download",
        &fake.url(),
        &[("pattern", "bundle"), ("path", "restored")],
        Env {
            process,
            ..Env::default()
        },
        GUARD,
    )?;
    Ok((scratch, ran, blob))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_slow_response_header_is_not_cut_by_the_chunk_deadline() -> Result<()> {
    let zip = zip_of(&[("a.txt", b"slow but valid")])?;
    let (scratch, ran, blob) = download_from(
        zip,
        Some(Duration::from_millis(3000)),
        &[
            ("VELNOR_ARTIFACT_CALL_TIMEOUT_MS", "1000"),
            ("VELNOR_ARTIFACT_BLOB_BASE_MS", "1"),
        ],
    )
    .await?;
    assert_eq!(ran.code, Some(0), "{}", ran.stdout);
    assert_eq!(
        std::fs::read(scratch.workspace().join("restored/a.txt"))?,
        b"slow but valid"
    );
    assert_eq!(blob.arrivals(), 1, "{}", ran.stdout);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_response_header_that_never_arrives_fails_by_the_header_wait() -> Result<()> {
    let zip = zip_of(&[("a.txt", b"never sent")])?;
    let (_scratch, ran, blob) = download_from(
        zip,
        None,
        &[
            ("VELNOR_ARTIFACT_HEADER_WAIT_MS", "500"),
            ("VELNOR_ARTIFACT_BLOB_BASE_MS", "1"),
        ],
    )
    .await?;
    assert_eq!(ran.code, Some(1), "{}", ran.stdout);
    assert_eq!(
        error_lines(&ran.stdout),
        [
            "::error::Unable to download artifact(s): Unable to download and extract artifact: Artifact download failed after 5 retries."
        ],
        "{}",
        ran.stdout
    );
    assert_eq!(blob.arrivals(), ATTEMPTS, "{}", ran.stdout);
    Ok(())
}
