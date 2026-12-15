// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

pub(crate) fn hang_up() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap_or_else(|e| unreachable!("{e}"));
    let address = listener
        .local_addr()
        .unwrap_or_else(|e| unreachable!("{e}"));
    thread::spawn(move || listener.incoming().for_each(drop));
    format!("http://{address}")
}

pub(crate) fn serve(responses: BTreeMap<String, String>) -> String {
    serve_with_status(
        responses
            .into_iter()
            .map(|(path, body)| (path, (200, body)))
            .collect(),
    )
}

pub(crate) fn serve_with_status(responses: BTreeMap<String, (u16, String)>) -> String {
    serve_recording(responses).0
}

pub(crate) fn serve_recording(
    responses: BTreeMap<String, (u16, String)>,
) -> (String, Arc<Mutex<Vec<String>>>) {
    let log = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&log);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap_or_else(|e| unreachable!("{e}"));
    let address = listener
        .local_addr()
        .unwrap_or_else(|e| unreachable!("{e}"));
    thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut request = Vec::new();
            let mut byte = [0_u8; 1];
            while !request.ends_with(b"\r\n\r\n") && stream.read(&mut byte).is_ok_and(|n| n == 1) {
                request.push(byte[0]);
            }
            let text = String::from_utf8_lossy(&request).into_owned();
            let path = text.split_whitespace().nth(1).unwrap_or_default();
            seen.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(path.to_owned());
            let (code, body) = responses
                .get(path)
                .map_or((404, String::new()), |(code, body)| (*code, body.clone()));
            let status = match code {
                200 => "200 OK".to_owned(),
                404 => "404 Not Found".to_owned(),
                other => format!("{other} Error"),
            };
            let reply = format!(
                "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(reply.as_bytes()).ok();
        }
    });
    (format!("http://{address}"), log)
}

pub(crate) fn serve_tls(
    config: Arc<rustls::ServerConfig>,
    reply: fn(&str) -> &'static str,
) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap_or_else(|e| unreachable!("{e}"));
    let url = format!(
        "https://{}",
        listener
            .local_addr()
            .unwrap_or_else(|e| unreachable!("{e}"))
    );
    thread::spawn(move || {
        for tcp in listener.incoming().flatten() {
            let Ok(connection) = rustls::ServerConnection::new(Arc::clone(&config)) else {
                continue;
            };
            let mut stream = rustls::StreamOwned::new(connection, tcp);
            let mut request = [0_u8; 4096];
            let read = stream.read(&mut request).unwrap_or(0);
            let body = reply(&String::from_utf8_lossy(&request[..read]));
            drop(write!(
                stream,
                "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            ));
            stream.conn.send_close_notify();
            drop(stream.flush());
        }
    });
    url
}
