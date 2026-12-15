// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

pub(crate) struct Api {
    pub(crate) url: String,
    pub(crate) requests: Arc<Mutex<Vec<String>>>,
}

pub(crate) fn serve(status: u16) -> Result<Api, Box<dyn Error>> {
    serve_body(status, "")
}

pub(crate) fn serve_body(status: u16, body: &str) -> Result<Api, Box<dyn Error>> {
    serve_response(status, body, "", Duration::ZERO)
}

pub(crate) fn serve_after(status: u16, body: &str, delay: Duration) -> Result<Api, Box<dyn Error>> {
    serve_response(status, body, "", delay)
}

pub(crate) fn serve_redirect(location: &str) -> Result<Api, Box<dyn Error>> {
    serve_response(
        301,
        "",
        &format!("Location: {location}\r\n"),
        Duration::ZERO,
    )
}

fn serve_response(
    status: u16,
    body: &str,
    headers: &str,
    delay: Duration,
) -> Result<Api, Box<dyn Error>> {
    let body = body.to_owned();
    let headers = headers.to_owned();
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let url = format!("http://{}", listener.local_addr()?);
    let requests = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&requests);
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut buffer = [0_u8; 4096];
            let read = stream.read(&mut buffer).unwrap_or(0);
            let text = String::from_utf8_lossy(&buffer[..read]).to_lowercase();
            let first = text.lines().next().unwrap_or_default().to_owned();
            let bearer = text
                .lines()
                .find(|line| line.starts_with("authorization:"))
                .unwrap_or_default()
                .to_owned();
            if let Ok(mut seen) = seen.lock() {
                seen.push(format!("{first} | {bearer}"));
            }
            thread::sleep(delay);
            drop(
                stream.write_all(
                    format!(
                        "HTTP/1.1 {status} X\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    )
                    .as_bytes(),
                ),
            );
        }
    });
    Ok(Api { url, requests })
}
