// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::os::unix::fs::FileExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use ureq::http::Response;
use ureq::tls::{RootCerts, TlsConfig};

use crate::error::CiError;

mod parts;
mod source;

const PARTS: u64 = 8;
const MIN_PART: u64 = 8 << 20;
const STALL_WINDOW: Duration = Duration::from_secs(30);
const STALL_BYTES: u64 = 1 << 20;
const BACKOFF: Duration = Duration::from_millis(500);
const PART_FAILURES: u32 = 32;
const REFRESHES: u32 = 32;
const BUFFER: usize = 1 << 16;
const REDIRECTS: u32 = 10;
const RELEASE_STORAGE_REFUSED: u16 = 618;

pub(super) struct Request<'a> {
    pub(super) url: String,
    pub(super) headers: Vec<(&'static str, String)>,
    pub(super) what: String,
    pub(super) roots: RootCerts,
    pub(super) refused: &'a (dyn Fn(&mut Response<ureq::Body>) -> CiError + Sync),
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Policy {
    pub(super) parts: u64,
    pub(super) min_part: u64,
    pub(super) stall_window: Duration,
    pub(super) stall_bytes: u64,
    pub(super) attempts: u32,
    pub(super) deadline: Duration,
    pub(super) connect_timeout: Duration,
    pub(super) backoff: Duration,
}

impl Policy {
    pub(super) fn new(deadline: Duration, connect_timeout: Duration, attempts: u32) -> Self {
        Self {
            parts: PARTS,
            min_part: MIN_PART,
            stall_window: STALL_WINDOW,
            stall_bytes: STALL_BYTES,
            attempts,
            deadline,
            connect_timeout,
            backoff: BACKOFF,
        }
    }
}

struct Target {
    url: String,
    headers: Vec<(&'static str, String)>,
    served: AtomicBool,
}

enum Failure {
    Retry(CiError),
    Expired(String),
    Fatal(CiError),
}

struct Fetch<'a> {
    request: &'a Request<'a>,
    policy: Policy,
    agent: ureq::Agent,
    started: Instant,
    target: Mutex<Option<Arc<Target>>>,
    refreshes: AtomicU32,
    failures: AtomicU32,
    cancelled: AtomicBool,
}

pub(super) fn unlinked(scratch: &Path) -> Result<File, String> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(scratch)
        .map_err(|e| format!("cannot create {}: {e}", scratch.display()))?;
    fs::remove_file(scratch).map_err(|e| format!("cannot unlink {}: {e}", scratch.display()))?;
    Ok(file)
}

pub(super) fn download(
    request: &Request<'_>,
    policy: Policy,
    limit: u64,
    file: &File,
) -> Result<u64, CiError> {
    let fetch = Fetch::new(request, policy);
    let (size, parts) = fetch
        .run(limit, file)
        .map_err(|error| error.context(&request.what))?;
    report(&fetch, size, parts);
    Ok(size)
}

fn report(fetch: &Fetch<'_>, size: u64, parts: usize) {
    let line = format!(
        "{}: {size} bytes in {parts} part(s), {:.1} s, {} retried",
        fetch.request.what,
        fetch.started.elapsed().as_secs_f64(),
        fetch.failures.load(Ordering::Relaxed),
    );
    eprintln!("{}", crate::escape::stderr_line(&line));
}

impl<'a> Fetch<'a> {
    fn new(request: &'a Request<'a>, policy: Policy) -> Self {
        let mut builder = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .max_redirects(0)
            .max_redirects_will_error(false)
            .timeout_connect(Some(policy.connect_timeout))
            .timeout_recv_response(Some(policy.stall_window))
            .timeout_per_read(Some(policy.stall_window))
            .tls_config(
                TlsConfig::builder()
                    .root_certs(request.roots.clone())
                    .build(),
            );
        if !source::is_plain_http(&request.url) {
            builder = builder.https_only(true);
        }
        Self {
            request,
            policy,
            agent: builder.build().into(),
            started: Instant::now(),
            target: Mutex::new(None),
            refreshes: AtomicU32::new(0),
            failures: AtomicU32::new(0),
            cancelled: AtomicBool::new(false),
        }
    }

    fn run(&self, limit: u64, file: &File) -> Result<(u64, usize), CiError> {
        let mut tries = 0;
        loop {
            let failure = match self.probe(limit, file) {
                Ok(Probe::Whole(size)) => return Ok((size, 1)),
                Ok(Probe::Ranged(size)) => return self.parts(size, file).map(|n| (size, n)),
                Err(failure) => failure,
            };
            tries += 1;
            let error = match failure {
                Failure::Fatal(error) => return Err(error),
                Failure::Retry(error) => error,
                Failure::Expired(_) => {
                    tries -= 1;
                    continue;
                }
            };
            if tries >= self.policy.attempts || self.remaining().is_none() {
                return Err(error.context(&format!("failed after {tries} attempts")));
            }
            self.pause(tries);
        }
    }

    fn probe(&self, limit: u64, file: &File) -> Result<Probe, Failure> {
        let (target, response) = self.open(Some((0, 0)))?;
        match response.status().as_u16() {
            206 => {
                let (_, total) = content_range(&response)
                    .ok_or_else(|| fatal("a partial answer has no readable Content-Range"))?;
                if total > limit {
                    return Err(too_large(limit));
                }
                target.served.store(true, Ordering::Relaxed);
                Ok(Probe::Ranged(total))
            }
            200 => {
                target.served.store(true, Ordering::Relaxed);
                self.whole(response, limit, file).map(Probe::Whole)
            }
            416 if header(&response, "content-range") == Some("bytes */0") => {
                file.set_len(0).map_err(|e| write_failed(&e))?;
                Ok(Probe::Whole(0))
            }
            status => Err(self.refusal(&target, status)),
        }
    }

    fn whole(
        &self,
        response: Response<ureq::Body>,
        limit: u64,
        file: &File,
    ) -> Result<u64, Failure> {
        let declared = header(&response, "content-length").and_then(|v| v.parse::<u64>().ok());
        if declared.is_some_and(|length| length > limit) {
            return Err(too_large(limit));
        }
        file.set_len(0).map_err(|e| write_failed(&e))?;
        let mut size = 0;
        self.copy(response, file, &mut size, limit.saturating_add(1), 0)?;
        if size > limit {
            return Err(too_large(limit));
        }
        match declared {
            Some(length) if length != size => Err(retry(format!(
                "the connection ended after {size} of {length} bytes"
            ))),
            _ => Ok(size),
        }
    }

    fn copy(
        &self,
        response: Response<ureq::Body>,
        file: &File,
        offset: &mut u64,
        end: u64,
        floor: u64,
    ) -> Result<(), Failure> {
        let mut reader = response.into_body().into_reader();
        let mut buffer = vec![0_u8; BUFFER];
        let (mut window, mut brought) = (Instant::now(), 0_u64);
        while *offset < end {
            let want = usize::try_from(end - *offset).map_or(BUFFER, |left| left.min(BUFFER));
            let read = match reader.read(&mut buffer[..want]) {
                Ok(0) => break,
                Ok(read) => read,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(retry(format!("the body broke off ({})", e.kind()))),
            };
            file.write_all_at(&buffer[..read], *offset)
                .map_err(|e| write_failed(&e))?;
            *offset += read as u64;
            brought += read as u64;
            if self.cancelled.load(Ordering::Relaxed) {
                return Err(Failure::Fatal(CiError::new(
                    "cancelled after another part failed",
                )));
            }
            if self.remaining().is_none() {
                return Err(fatal("the download ran out of time"));
            }
            if window.elapsed() >= self.policy.stall_window {
                if brought < floor && *offset < end {
                    return Err(retry(format!(
                        "stalled at {brought} bytes in {:?}",
                        self.policy.stall_window
                    )));
                }
                (window, brought) = (Instant::now(), 0);
            }
        }
        Ok(())
    }

    fn remaining(&self) -> Option<Duration> {
        self.policy
            .deadline
            .checked_sub(self.started.elapsed())
            .filter(|left| !left.is_zero())
    }

    fn pause(&self, failures: u32) {
        let wait = self.policy.backoff.saturating_mul(failures);
        thread::sleep(
            self.remaining()
                .map_or(Duration::ZERO, |left| wait.min(left)),
        );
    }
}

enum Probe {
    Whole(u64),
    Ranged(u64),
}

impl Target {
    fn new(url: String, headers: Vec<(&'static str, String)>) -> Self {
        Self {
            url,
            headers,
            served: AtomicBool::new(false),
        }
    }
}

fn retry(message: String) -> Failure {
    Failure::Retry(CiError::new(message))
}

fn fatal(message: &str) -> Failure {
    Failure::Fatal(CiError::new(message))
}

fn too_large(limit: u64) -> Failure {
    fatal(&format!("response is larger than {limit} bytes"))
}

fn write_failed(error: &io::Error) -> Failure {
    fatal(&format!("cannot write the download: {error}"))
}

fn header<'r>(response: &'r Response<ureq::Body>, name: &str) -> Option<&'r str> {
    response.headers().get(name)?.to_str().ok()
}

fn content_range(response: &Response<ureq::Body>) -> Option<(Option<u64>, u64)> {
    let (range, total) = header(response, "content-range")?
        .strip_prefix("bytes ")?
        .split_once('/')?;
    let first = range
        .split_once('-')
        .and_then(|(first, _)| first.parse().ok());
    Some((first, total.parse().ok()?))
}

#[cfg(test)]
#[path = "ranged_tests.rs"]
mod tests;
