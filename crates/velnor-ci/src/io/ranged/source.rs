// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::sync::atomic::Ordering;
use std::sync::{Arc, PoisonError};

use ureq::http::Response;

use super::{
    Failure, Fetch, REDIRECTS, REFRESHES, RELEASE_STORAGE_REFUSED, Target, fatal, header, retry,
};

impl Fetch<'_> {
    pub(super) fn open(
        &self,
        range: Option<(u64, u64)>,
    ) -> Result<(Arc<Target>, Response<ureq::Body>), Failure> {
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

    fn locate(&self, range: Option<(u64, u64)>) -> Result<(Target, Response<ureq::Body>), Failure> {
        let request = self.request;
        let (mut url, mut headers) = (request.url.clone(), request.headers.clone());
        for hop in 0..=REDIRECTS {
            let mut response = self.get(&url, &headers, range)?;
            let status = response.status().as_u16();
            match status {
                301 | 302 | 303 | 307 | 308 => {
                    let location = header(&response, "location")
                        .filter(|location| {
                            is_https(location)
                                || (is_plain_http(&request.url) && is_plain_http(location))
                        })
                        .ok_or_else(|| fatal("the redirect has no usable Location"))?;
                    location.clone_into(&mut url);
                    headers.retain(|(name, _)| *name != "Authorization");
                }
                _ if hop > 0 || matches!(status, 200 | 206 | 416) => {
                    return Ok((Target::new(url, headers), response));
                }
                _ => {
                    let error = (request.refused)(&mut response);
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

    pub(super) fn refusal(&self, target: &Arc<Target>, status: u16) -> Failure {
        let message = format!("the download answered http status: {status}");
        match status {
            401 | 403 | 404 | RELEASE_STORAGE_REFUSED => {
                let mut current = self.target.lock().unwrap_or_else(PoisonError::into_inner);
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
}

fn describe(error: &ureq::Error) -> String {
    match error {
        ureq::Error::Io(e) => format!("the connection failed ({})", e.kind()),
        ureq::Error::Timeout(which) => format!("timed out ({which})"),
        ureq::Error::HostNotFound => "the host was not found".to_owned(),
        ureq::Error::ConnectionFailed => "the connection failed".to_owned(),
        _ => "the request failed".to_owned(),
    }
}

fn is_https(url: &str) -> bool {
    url.get(..8)
        .is_some_and(|s| s.eq_ignore_ascii_case("https://"))
}

pub(super) fn is_plain_http(url: &str) -> bool {
    url.get(..7)
        .is_some_and(|s| s.eq_ignore_ascii_case("http://"))
}
