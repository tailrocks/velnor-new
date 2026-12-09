// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;

use serde::de::DeserializeOwned;

use crate::error::CiError;
use crate::github::{ApiJob, ApiPage, ApiRunJob, GitHub, parse};

pub const JOB_PAGES: u32 = 6;
pub const JOBS_PER_PAGE: usize = 100;
const MAX_JOBS: usize = JOB_PAGES as usize * JOBS_PER_PAGE;

pub trait Listed {
    fn id(&self) -> u64;
}

impl Listed for ApiJob {
    fn id(&self) -> u64 {
        self.id
    }
}

impl Listed for ApiRunJob {
    fn id(&self) -> u64 {
        self.id
    }
}

pub fn list_jobs<T: DeserializeOwned + Listed>(
    github: &dyn GitHub,
    run_id: u64,
    path: impl Fn(u32) -> String,
) -> Result<Vec<T>, CiError> {
    let mut all = Vec::new();
    let mut seen = BTreeSet::new();
    let mut advertised = None;
    for page in 1..=JOB_PAGES {
        let ApiPage { total_count, items } =
            parse::<ApiPage<T>>(&github.get(&path(page))?, "jobs")?;
        match advertised {
            None if total_count > MAX_JOBS => {
                return Err(CiError::new(format!(
                    "run {run_id} lists {total_count} jobs, more than the {MAX_JOBS} that are read; \
                     refusing incomplete jobs data"
                )));
            }
            Some(first) if first != total_count => {
                return Err(CiError::new(format!(
                    "run {run_id} jobs listing changed during pagination; refusing inconsistent jobs data"
                )));
            }
            _ => {}
        }
        advertised = Some(total_count);
        let empty = items.is_empty();
        all.extend(items.into_iter().filter(|job: &T| seen.insert(job.id())));
        if all.len() == total_count {
            return Ok(all);
        }
        if empty || all.len() > total_count {
            return Err(incomplete(run_id, total_count, all.len(), page));
        }
    }
    Err(incomplete(
        run_id,
        advertised.unwrap_or_default(),
        all.len(),
        JOB_PAGES,
    ))
}

fn incomplete(run_id: u64, total: usize, read: usize, page: u32) -> CiError {
    CiError::new(format!(
        "run {run_id} lists {total} jobs and returned {read} distinct by page {page}; \
         refusing incomplete jobs data"
    ))
}
