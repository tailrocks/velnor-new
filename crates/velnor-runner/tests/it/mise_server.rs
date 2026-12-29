// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use anyhow::{Context, Result};

pub(crate) enum Reply {
    Body(Vec<u8>),
    Hooked {
        before: Box<dyn Fn() + Send + Sync>,
        body: Vec<u8>,
    },
    Stall {
        announced: usize,
        partial: Vec<u8>,
    },
    Split {
        first: Vec<u8>,
        rest: Vec<u8>,
        release: Arc<(Mutex<bool>, Condvar)>,
    },
    Status(u16),
}

pub(crate) struct Server {
    port: u16,
    requests: Arc<Mutex<Vec<String>>>,
    stopping: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

fn request_line(stream: &mut TcpStream) -> Option<String> {
    let mut seen = Vec::new();
    let mut byte = [0_u8; 1];
    while !seen.ends_with(b"\r\n\r\n") {
        if stream.read(&mut byte).ok()? == 0 {
            return None;
        }
        seen.push(byte[0]);
    }
    let text = String::from_utf8_lossy(&seen);
    Some(text.lines().next()?.to_owned())
}

fn answer(mut stream: TcpStream, reply: &Reply) {
    if let Reply::Hooked { before, .. } = reply {
        before();
    }
    let _ = match reply {
        Reply::Body(body) | Reply::Hooked { body, .. } => {
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            stream
                .write_all(head.as_bytes())
                .and_then(|()| stream.write_all(body))
        }
        Reply::Status(code) => stream.write_all(
            format!("HTTP/1.1 {code} Status\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                .as_bytes(),
        ),
        Reply::Stall { announced, partial } => {
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {announced}\r\nConnection: close\r\n\r\n"
            );
            let sent = stream
                .write_all(head.as_bytes())
                .and_then(|()| stream.write_all(partial))
                .and_then(|()| stream.flush());
            let mut sink = [0_u8; 64];
            while sent.is_ok() && stream.read(&mut sink).is_ok_and(|read| read > 0) {}
            Ok(())
        }
        Reply::Split {
            first,
            rest,
            release,
        } => {
            let total = first.len() + rest.len();
            let head =
                format!("HTTP/1.1 200 OK\r\nContent-Length: {total}\r\nConnection: close\r\n\r\n");
            let sent = stream
                .write_all(head.as_bytes())
                .and_then(|()| stream.write_all(first))
                .and_then(|()| stream.flush());
            if sent.is_ok() {
                let (lock, ready) = &**release;
                let guard = lock.lock().unwrap_or_else(PoisonError::into_inner);
                let (guard, _) = ready
                    .wait_timeout_while(guard, Duration::from_secs(15), |released| !*released)
                    .unwrap_or_else(PoisonError::into_inner);
                let released = *guard;
                drop(guard);
                if released {
                    let _ = stream.write_all(rest).and_then(|()| stream.flush());
                }
            }
            Ok(())
        }
    };
    let _ = stream.shutdown(Shutdown::Both);
}

impl Server {
    pub(crate) fn serve(reply: Reply) -> Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").context("bind the loopback server")?;
        let port = listener.local_addr().context("the server address")?.port();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let stopping = Arc::new(AtomicBool::new(false));
        let reply = Arc::new(reply);
        let thread = {
            let (requests, stopping) = (Arc::clone(&requests), Arc::clone(&stopping));
            std::thread::spawn(move || {
                for stream in listener.incoming() {
                    if stopping.load(Ordering::SeqCst) {
                        break;
                    }
                    let Ok(mut stream) = stream else { continue };
                    let (requests, reply) = (Arc::clone(&requests), Arc::clone(&reply));
                    std::thread::spawn(move || {
                        if let Some(line) = request_line(&mut stream) {
                            requests
                                .lock()
                                .unwrap_or_else(PoisonError::into_inner)
                                .push(line);
                            answer(stream, &reply);
                        }
                    });
                }
            })
        };
        Ok(Self {
            port,
            requests,
            stopping,
            thread: Some(thread),
        })
    }

    pub(crate) fn base(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    pub(crate) fn requests(&self) -> Vec<String> {
        self.requests
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(("127.0.0.1", self.port));
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
