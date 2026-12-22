// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

pub(super) const SIZE: usize = 8000;

#[derive(Clone, Debug)]
pub(super) struct Seen {
    pub(super) target: String,
    pub(super) headers: String,
    pub(super) range: Option<(usize, usize)>,
}

pub(super) enum Reply {
    Full(String, Vec<u8>),
    Stall(String, Vec<u8>),
    Trickle(String, Vec<u8>),
    Slow(String, Vec<u8>),
    Drop,
}

pub(super) struct Server {
    pub(super) url: String,
    seen: Arc<Mutex<Vec<Seen>>>,
}

impl Server {
    pub(super) fn seen(&self) -> Vec<Seen> {
        self.seen.lock().expect("log").clone()
    }
}

pub(super) fn serve(handler: impl Fn(&Seen) -> Reply + Send + Sync + 'static) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let url = format!("http://{}", listener.local_addr().expect("address"));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (log, handler) = (Arc::clone(&seen), Arc::new(handler));
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let (log, handler) = (Arc::clone(&log), Arc::clone(&handler));
            thread::spawn(move || answer(stream, &log, &*handler));
        }
    });
    Server { url, seen }
}

pub(super) fn answer(
    mut stream: TcpStream,
    log: &Mutex<Vec<Seen>>,
    handler: &dyn Fn(&Seen) -> Reply,
) {
    let mut reader = BufReader::new(&stream);
    let mut lines = Vec::new();
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
            break;
        }
        lines.push(line.to_ascii_lowercase());
    }
    let Some(first) = lines.first() else { return };
    let seen = Seen {
        target: first.split(' ').nth(1).unwrap_or_default().to_owned(),
        headers: lines.concat(),
        range: lines.iter().find_map(|line| {
            let (a, b) = line.strip_prefix("range: bytes=")?.trim().split_once('-')?;
            Some((a.parse().ok()?, b.parse().ok()?))
        }),
    };
    log.lock().expect("log").push(seen.clone());
    let head = |head: String| format!("HTTP/1.1 {head}Connection: close\r\n\r\n").into_bytes();
    match handler(&seen) {
        Reply::Full(headers, body) => {
            drop(stream.write_all(&head(headers)));
            drop(stream.write_all(&body));
        }
        Reply::Stall(headers, body) => {
            drop(stream.write_all(&head(headers)));
            drop(stream.write_all(&body));
            thread::sleep(Duration::from_secs(5));
        }
        Reply::Trickle(headers, body) => {
            drop(stream.write_all(&head(headers)));
            for byte in body.iter().take(100) {
                if stream.write_all(&[*byte]).is_err() {
                    break;
                }
                thread::sleep(Duration::from_millis(50));
            }
        }
        Reply::Slow(headers, body) => {
            drop(stream.write_all(&head(headers)));
            for chunk in body.chunks(1000) {
                drop(stream.write_all(chunk));
                thread::sleep(Duration::from_millis(100));
            }
        }
        Reply::Drop => {}
    }
}

pub(super) fn data() -> Vec<u8> {
    (0..SIZE)
        .map(|i| u8::try_from(i % 251).expect("byte"))
        .collect()
}

pub(super) fn status(line: &str) -> Reply {
    Reply::Full(format!("{line}\r\nContent-Length: 0\r\n"), Vec::new())
}

pub(super) fn redirect(to: &str) -> Reply {
    Reply::Full(
        format!("302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\n"),
        Vec::new(),
    )
}

pub(super) fn partial(first: usize, last: usize, total: usize) -> (String, Vec<u8>) {
    let headers = format!(
        "206 Partial Content\r\nContent-Range: bytes {first}-{last}/{total}\r\nContent-Length: {}\r\n",
        last - first + 1
    );
    (headers, data()[first..=last].to_vec())
}

pub(super) fn ranges(seen: &Seen) -> Reply {
    let (first, last) = seen.range.expect("range");
    let (headers, body) = partial(first, last.min(SIZE - 1), SIZE);
    Reply::Full(headers, body)
}

pub(super) fn cut(seen: &Seen, sent: usize) -> Reply {
    let (first, last) = seen.range.expect("range");
    let (headers, body) = partial(first, last, SIZE);
    Reply::Full(headers, body[..sent].to_vec())
}

pub(super) fn first_of_second_part(seen: &Seen, done: &AtomicU32) -> bool {
    seen.range == Some((2000, 3999)) && done.fetch_add(1, Ordering::SeqCst) == 0
}

pub(super) fn api_for(storage: &str) -> Server {
    let location = format!("{storage}/blob?sig=secret-signature");
    serve(move |_| redirect(&location))
}
