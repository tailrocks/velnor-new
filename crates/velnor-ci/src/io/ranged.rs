// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

//! The one way to fetch a large artifact or asset: parallel byte ranges into one file, each
//! resumed after a broken or stalled connection.
//!
//! GitHub's storage limits each connection, not the client, so one stream is many times slower
//! than several. The API answers with a redirect to a signed URL. That URL carries its own
//! credential and expires, so it is asked for again when storage refuses it, the token is never
//! sent to it, and neither one appears in an error or a log line.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::os::unix::fs::FileExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use ureq::http::Response;
use ureq::tls::{RootCerts, TlsConfig};

use crate::error::CiError;

const PARTS: u64 = 8;
const MIN_PART: u64 = 8 << 20;
const STALL_WINDOW: Duration = Duration::from_secs(30);
const STALL_BYTES: u64 = 1 << 20;
const BACKOFF: Duration = Duration::from_millis(500);
/// Failures one part may have in all, however much each try brought.
const PART_FAILURES: u32 = 32;
/// Fresh signed URLs one download may ask for after storage refused an older one.
const REFRESHES: u32 = 32;
const BUFFER: usize = 1 << 16;
const REDIRECTS: u32 = 10;

/// What to fetch: an API address that answers with the bytes or with a redirect to them.
pub(super) struct Request<'a> {
    pub(super) url: String,
    /// Sent to `url` only, never to the address it redirects to.
    pub(super) headers: Vec<(&'static str, String)>,
    /// How errors and reports name the request. It holds no secret.
    pub(super) what: String,
    pub(super) roots: RootCerts,
    /// Turns a failed API answer into the caller's error.
    pub(super) refused: &'a (dyn Fn(&mut Response<ureq::Body>) -> CiError + Sync),
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Policy {
    pub(super) parts: u64,
    pub(super) min_part: u64,
    /// A connection that brings fewer than `stall_bytes` in this time is dropped.
    pub(super) stall_window: Duration,
    pub(super) stall_bytes: u64,
    /// Failures in a row, with no byte received, that end a part.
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
    /// Whether this address has served bytes, so that a later refusal means it expired.
    served: AtomicBool,
}

enum Failure {
    /// Trying again may work.
    Retry(CiError),
    /// The signed URL is no longer accepted.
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

/// A new empty file that has no name any more, so nothing is left behind.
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

/// Writes the whole body of `request` to `file` from offset 0 and returns its length, which is
/// at most `limit`. The caller checks what the bytes are.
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
        if !is_plain_http(&request.url) {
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

    /// The first request asks for one byte: a 206 gives the total size, and a 200 says the
    /// server has no ranges, so its body is the whole file.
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
                Failure::Expired(message) => CiError::new(message),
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
            200 => self.whole(response, limit, file).map(Probe::Whole),
            // A range of an empty file cannot be satisfied.
            416 if header(&response, "content-range") == Some("bytes */0") => {
                file.set_len(0).map_err(|e| write_failed(&e))?;
                Ok(Probe::Whole(0))
            }
            status => Err(self.refusal(&target, status)),
        }
    }

    /// One stream, from the start: there is nothing to resume from.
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
        self.copy(response, file, &mut size, limit.saturating_add(1))?;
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

    fn parts(&self, size: u64, file: &File) -> Result<usize, CiError> {
        let ranges = split(size, self.policy.parts, self.policy.min_part);
        // The first real failure, not the cancellations it causes in the other parts.
        let first: Mutex<Option<CiError>> = Mutex::new(None);
        let fail = |error| {
            if !self.cancelled.swap(true, Ordering::Relaxed) {
                *first.lock().unwrap_or_else(PoisonError::into_inner) = Some(error);
            }
        };
        thread::scope(|scope| {
            let workers: Vec<_> = ranges
                .iter()
                .map(|&(start, end)| {
                    scope.spawn(move || self.part(start, end, size, file).map_err(fail))
                })
                .collect();
            for worker in workers {
                if worker.join().is_err() {
                    fail(CiError::new("a download worker panicked"));
                }
            }
        });
        first
            .into_inner()
            .unwrap_or_else(PoisonError::into_inner)
            .map_or(Ok(ranges.len()), Err)
    }

    /// Fetch `start..end`, asking only for what is still missing after each broken try.
    fn part(&self, start: u64, end: u64, total: u64, file: &File) -> Result<(), CiError> {
        let (mut offset, mut in_a_row, mut in_all) = (start, 0, 0);
        while offset < end {
            if self.cancelled.load(Ordering::Relaxed) {
                return Err(CiError::new("cancelled after another part failed"));
            }
            let before = offset;
            let failure = match self.range(&mut offset, end, total, file) {
                Ok(()) if offset >= end => break,
                Ok(()) => retry("the connection ended early".to_owned()),
                Err(failure) => failure,
            };
            let (message, expired) = match failure {
                Failure::Fatal(error) => return Err(error),
                Failure::Retry(error) => (error.to_string(), false),
                Failure::Expired(message) => (message, true),
            };
            self.failures.fetch_add(1, Ordering::Relaxed);
            in_all += 1;
            if offset > before {
                in_a_row = 0;
            } else if !expired {
                in_a_row += 1;
            }
            if in_a_row >= self.policy.attempts
                || in_all >= PART_FAILURES
                || self.remaining().is_none()
            {
                return Err(CiError::new(format!(
                    "bytes {start}-{}: {message}; failed after {in_all} attempts, {} bytes short",
                    end - 1,
                    end - offset,
                )));
            }
            if !expired {
                self.pause(in_a_row.max(1));
            }
        }
        Ok(())
    }

    fn range(&self, offset: &mut u64, end: u64, total: u64, file: &File) -> Result<(), Failure> {
        let (target, response) = self.open(Some((*offset, end - 1)))?;
        match response.status().as_u16() {
            206 => {}
            status => return Err(self.refusal(&target, status)),
        }
        let (first, reported) = content_range(&response)
            .ok_or_else(|| fatal("a partial answer has no readable Content-Range"))?;
        if reported != total {
            return Err(fatal(&format!(
                "the server reports a total of {reported} bytes after {total}"
            )));
        }
        if first != Some(*offset) {
            return Err(fatal(
                "the server answered another range than the one asked",
            ));
        }
        target.served.store(true, Ordering::Relaxed);
        self.copy(response, file, offset, end)
    }

    /// Copy the body to `file` at `offset`, which advances with every byte written, up to `end`.
    fn copy(
        &self,
        response: Response<ureq::Body>,
        file: &File,
        offset: &mut u64,
        end: u64,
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
                if brought < self.policy.stall_bytes && *offset < end {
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

    /// Send a GET for `range` to the current address, asking the API for it when there is none.
    fn open(
        &self,
        range: Option<(u64, u64)>,
    ) -> Result<(Arc<Target>, Response<ureq::Body>), Failure> {
        // Held while the address is asked for, so that the parts share one answer.
        let mut current = self.target.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(target) = current.clone() {
            drop(current);
            let response = self.get(&target.url, &target.headers, range)?;
            return Ok((target, response));
        }
        let (target, response) = self.locate(range)?;
        let target = Arc::new(target);
        *current = Some(Arc::clone(&target));
        Ok((target, response))
    }

    /// Ask the API and follow its redirects. As everywhere in this crate, a redirected request
    /// carries no `Authorization`; the other headers stay.
    fn locate(&self, range: Option<(u64, u64)>) -> Result<(Target, Response<ureq::Body>), Failure> {
        let request = self.request;
        let (mut url, mut headers) = (request.url.clone(), request.headers.clone());
        for hop in 0..=REDIRECTS {
            let mut response = self.get(&url, &headers, range)?;
            let status = response.status().as_u16();
            match status {
                301 | 302 | 303 | 307 | 308 => {
                    let location = header(&response, "location")
                        // Plain HTTP only when the API itself is, as a local test server is.
                        .filter(|location| {
                            is_https(location)
                                || (is_plain_http(&request.url) && is_plain_http(location))
                        })
                        .ok_or_else(|| fatal("the redirect has no usable Location"))?;
                    location.clone_into(&mut url);
                    headers.retain(|(name, _)| *name != "Authorization");
                }
                // What storage answers is judged by the caller, which does not read the body.
                _ if hop > 0 || matches!(status, 200 | 206 | 416) => {
                    return Ok((Target::new(url, headers), response));
                }
                _ => {
                    let error = (request.refused)(&mut response);
                    // A listed artifact can answer 404 before it is readable; 410 is for good.
                    return Err(if status == 410 {
                        Failure::Fatal(error)
                    } else {
                        Failure::Retry(error)
                    });
                }
            }
        }
        Err(fatal("too many redirects"))
    }

    fn get(
        &self,
        url: &str,
        headers: &[(&'static str, String)],
        range: Option<(u64, u64)>,
    ) -> Result<Response<ureq::Body>, Failure> {
        let remaining = self
            .remaining()
            .ok_or_else(|| fatal("the download ran out of time"))?;
        let mut builder = self
            .agent
            .get(url)
            .config()
            .timeout_global(Some(remaining))
            .build()
            .header("User-Agent", "velnor-ci");
        for (name, value) in headers {
            builder = builder.header(*name, value);
        }
        if let Some((first, last)) = range {
            builder = builder.header("Range", format!("bytes={first}-{last}"));
        }
        builder.call().map_err(|error| retry(describe(&error)))
    }

    /// Storage answered `status` in place of bytes. Its body is not read: it can quote the URL.
    fn refusal(&self, target: &Arc<Target>, status: u16) -> Failure {
        let message = format!("the download answered http status: {status}");
        match status {
            401 | 403 | 404 => {
                let mut current = self.target.lock().unwrap_or_else(PoisonError::into_inner);
                // Another part may have replaced this address already.
                if current.as_ref().is_some_and(|c| Arc::ptr_eq(c, target)) {
                    if self.refreshes.fetch_add(1, Ordering::Relaxed) >= REFRESHES {
                        return fatal(&format!("{message} after {REFRESHES} fresh URLs"));
                    }
                    *current = None;
                }
                if target.served.load(Ordering::Relaxed) {
                    Failure::Expired(message)
                } else {
                    retry(message)
                }
            }
            200 => fatal("the server stopped serving ranges"),
            408 | 429 | 500.. => retry(message),
            _ => fatal(&message),
        }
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

/// A transport error without its text: ureq quotes the URL in some of them.
fn describe(error: &ureq::Error) -> String {
    match error {
        ureq::Error::Io(e) => format!("the connection failed ({})", e.kind()),
        ureq::Error::Timeout(which) => format!("timed out ({which})"),
        ureq::Error::HostNotFound => "the host was not found".to_owned(),
        ureq::Error::ConnectionFailed => "the connection failed".to_owned(),
        _ => "the request failed".to_owned(),
    }
}

fn header<'r>(response: &'r Response<ureq::Body>, name: &str) -> Option<&'r str> {
    response.headers().get(name)?.to_str().ok()
}

/// The first byte and the total of `Content-Range: bytes first-last/total`.
fn content_range(response: &Response<ureq::Body>) -> Option<(Option<u64>, u64)> {
    let (range, total) = header(response, "content-range")?
        .strip_prefix("bytes ")?
        .split_once('/')?;
    let first = range
        .split_once('-')
        .and_then(|(first, _)| first.parse().ok());
    Some((first, total.parse().ok()?))
}

fn is_https(url: &str) -> bool {
    url.get(..8)
        .is_some_and(|s| s.eq_ignore_ascii_case("https://"))
}

fn is_plain_http(url: &str) -> bool {
    url.get(..7)
        .is_some_and(|s| s.eq_ignore_ascii_case("http://"))
}

/// `0..size` in at most `parts` half-open ranges of at least `min_part` bytes each.
fn split(size: u64, parts: u64, min_part: u64) -> Vec<(u64, u64)> {
    if size == 0 {
        return Vec::new();
    }
    let count = (size / min_part.max(1)).clamp(1, parts.max(1));
    let length = size.div_ceil(count);
    (0..count)
        .map(|index| (index * length, ((index + 1) * length).min(size)))
        .filter(|(start, end)| start < end)
        .collect()
}

#[cfg(test)]
#[path = "ranged_tests.rs"]
mod tests;
