// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;

pub(super) struct Scratch(pub(super) PathBuf);

impl Scratch {
    pub(super) fn new(name: &str) -> Self {
        let base = std::fs::canonicalize(std::env::temp_dir())
            .unwrap_or_else(|error| panic!("resolve the temp directory: {error}"));
        let root = base.join(format!("velnor-mise-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root)
            .unwrap_or_else(|error| panic!("create the scratch: {error}"));
        Self(root)
    }

    pub(super) fn entries(&self, directory: &str) -> Vec<String> {
        let mut names: Vec<String> =
            std::fs::read_dir(self.0.join(directory)).map_or_default(|entries| {
                entries
                    .filter_map(Result::ok)
                    .map(|entry| entry.file_name().to_string_lossy().into_owned())
                    .collect()
            });
        names.sort();
        names
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(super) enum Reply {
    Body(Vec<u8>),
    Zeros(u64),
    Stall { announced: u64, partial: Vec<u8> },
    Short { announced: u64, body: Vec<u8> },
    Redirect(String),
    Status(u16),
}

pub(super) struct Server {
    port: u16,
    requests: Arc<Mutex<Vec<String>>>,
    task: JoinHandle<()>,
}

async fn request_path(stream: &mut TcpStream) -> Option<String> {
    let mut seen = Vec::new();
    let mut byte = [0_u8; 1];
    while !seen.ends_with(b"\r\n\r\n") {
        if stream.read(&mut byte).await.ok()? == 0 {
            return None;
        }
        seen.push(byte[0]);
    }
    let text = String::from_utf8_lossy(&seen).into_owned();
    Some(text.lines().next()?.split(' ').nth(1)?.to_owned())
}

async fn head(stream: &mut TcpStream, status: &str, extra: &str) -> std::io::Result<()> {
    let text = format!("HTTP/1.1 {status}\r\n{extra}Connection: close\r\n\r\n");
    stream.write_all(text.as_bytes()).await
}

async fn answer(stream: &mut TcpStream, reply: Reply) -> std::io::Result<()> {
    match reply {
        Reply::Body(body) => {
            head(
                stream,
                "200 OK",
                &format!("Content-Length: {}\r\n", body.len()),
            )
            .await?;
            stream.write_all(&body).await
        }
        Reply::Zeros(total) => {
            head(stream, "200 OK", &format!("Content-Length: {total}\r\n")).await?;
            let chunk = vec![0_u8; 1 << 16];
            let mut left = total;
            while left > 0 {
                let size = usize::try_from(left.min(1 << 16)).unwrap_or(1 << 16);
                stream.write_all(&chunk[..size]).await?;
                left -= size as u64;
            }
            Ok(())
        }
        Reply::Stall { announced, partial } => {
            head(
                stream,
                "200 OK",
                &format!("Content-Length: {announced}\r\n"),
            )
            .await?;
            stream.write_all(&partial).await?;
            stream.flush().await?;
            let mut sink = [0_u8; 64];
            while stream.read(&mut sink).await.is_ok_and(|read| read > 0) {}
            Ok(())
        }
        Reply::Short { announced, body } => {
            head(
                stream,
                "200 OK",
                &format!("Content-Length: {announced}\r\n"),
            )
            .await?;
            stream.write_all(&body).await
        }
        Reply::Redirect(location) => {
            head(
                stream,
                "302 Found",
                &format!("Location: {location}\r\nContent-Length: 0\r\n"),
            )
            .await
        }
        Reply::Status(code) => {
            head(stream, &format!("{code} Status"), "Content-Length: 0\r\n").await
        }
    }
}

impl Server {
    pub(super) async fn start(handler: impl Fn(&str) -> Reply + Send + Sync + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .unwrap_or_else(|error| panic!("bind the loopback server: {error}"));
        let port = listener
            .local_addr()
            .unwrap_or_else(|error| panic!("the server address: {error}"))
            .port();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let handler = Arc::new(handler);
        let log = Arc::clone(&requests);
        let task = tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let (log, handler) = (Arc::clone(&log), Arc::clone(&handler));
                tokio::spawn(async move {
                    let Some(path) = request_path(&mut stream).await else {
                        return;
                    };
                    log.lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .push(path.clone());
                    let _ = answer(&mut stream, handler(&path)).await;
                    let _ = stream.shutdown().await;
                });
            }
        });
        Self {
            port,
            requests,
            task,
        }
    }

    pub(super) async fn serving(body: Vec<u8>) -> Self {
        Self::start(move |_| Reply::Body(body.clone())).await
    }

    pub(super) fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }

    pub(super) fn requests(&self) -> Vec<String> {
        self.requests
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}
