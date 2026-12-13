// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;

use serde::de::DeserializeOwned;

use crate::error::CiError;
use crate::github::{ApiJob, ApiPage, ApiRunJob, GitHub, parse};

const JOBS_PER_PAGE: usize = 100;

#[derive(Clone, Copy, Debug)]
pub enum JobPages {
    Carry,
    Verdict,
    All,
}

impl JobPages {
    fn data_limit(self) -> Option<u32> {
        match self {
            Self::Carry => Some(1),
            Self::Verdict => Some(6),
            Self::All => None,
        }
    }
}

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
    pages: JobPages,
    path: impl Fn(u32) -> String,
) -> Result<Vec<T>, CiError> {
    let page_limit = pages.data_limit();
    let job_limit = page_limit.map(|limit| limit as usize * JOBS_PER_PAGE);
    let mut all = Vec::new();
    let mut seen = BTreeSet::new();
    let mut advertised = None;
    for page in 1..=u32::MAX {
        let ApiPage { total_count, items } =
            parse::<ApiPage<T>>(&github.get(&path(page))?, "jobs")?;
        if advertised.is_some_and(|first| first != total_count) {
            return Err(CiError::new(format!(
                "run {run_id} jobs listing changed during pagination; refusing inconsistent jobs data"
            )));
        }
        if let Some(limit) = job_limit
            && total_count > limit
        {
            return Err(CiError::new(format!(
                "run {run_id} lists {total_count} jobs, more than the {limit} that are read; \
                 refusing incomplete jobs data"
            )));
        }
        advertised = Some(total_count);
        let page_len = items.len();
        let terminal_only = page_limit.is_some_and(|limit| page > limit);
        if page_len > JOBS_PER_PAGE || (terminal_only && page_len != 0) {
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
        let data_limit_reached = page_limit == Some(page)
            && (all.len() < total_count || matches!(pages, JobPages::Verdict));
        if page_len == 0 || all.len() > total_count || data_limit_reached {
            return Err(incomplete(run_id, total_count, all.len(), page));
        }
    }
    Err(incomplete(
        run_id,
        advertised.unwrap_or_default(),
        all.len(),
        u32::MAX,
    ))
}

fn incomplete(run_id: u64, total: usize, read: usize, page: u32) -> CiError {
    CiError::new(format!(
        "run {run_id} lists {total} jobs and returned {read} distinct by page {page}; \
         refusing incomplete jobs data"
    ))
}
