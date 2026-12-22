// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs::File;
use std::sync::atomic::Ordering;
use std::sync::{Mutex, PoisonError};
use std::thread;

use super::{Failure, Fetch, PART_FAILURES, content_range, fatal, retry};
use crate::error::CiError;

impl Fetch<'_> {
    pub(super) fn parts(&self, size: u64, file: &File) -> Result<usize, CiError> {
        file.set_len(size)
            .map_err(|e| CiError::new(format!("cannot size the download: {e}")))?;
        let ranges = split(size, self.policy.parts, self.policy.min_part);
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
        self.copy(response, file, offset, end, self.policy.stall_bytes)
    }
}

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
