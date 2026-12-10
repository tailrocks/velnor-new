// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;

use serde::de::DeserializeOwned;

use crate::error::CiError;
use crate::github::{ApiJob, ApiPage, ApiRunJob, GitHub, parse};

const JOB_PAGES: u32 = 6;
const JOBS_PER_PAGE: usize = 100;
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
    for page in 1..=JOB_PAGES + 1 {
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
        let page_len = items.len();
        if page_len > JOBS_PER_PAGE || (page > JOB_PAGES && page_len != 0) {
            return Err(incomplete(run_id, total_count, all.len(), page));
        }
        if items.iter().any(|job| !seen.insert(job.id())) {
            return Err(CiError::new(format!(
                "run {run_id} repeats a job ID on page {page}; refusing inconsistent jobs data"
            )));
        }
        all.extend(items);
        if all.len() == total_count && page_len < JOBS_PER_PAGE {
            return Ok(all);
        }
        if page_len == 0
            || all.len() > total_count
            || (page == JOB_PAGES && all.len() < total_count)
        {
            return Err(incomplete(run_id, total_count, all.len(), page));
        }
    }
    Err(incomplete(
        run_id,
        advertised.unwrap_or_default(),
        all.len(),
        JOB_PAGES + 1,
    ))
}

fn incomplete(run_id: u64, total: usize, read: usize, page: u32) -> CiError {
    CiError::new(format!(
        "run {run_id} lists {total} jobs and returned {read} distinct by page {page}; \
         refusing incomplete jobs data"
    ))
}
