// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::ids::JobId;
use crate::release_asset::ReleaseAsset;
use crate::repo::PrivateSources;

pub const PRIVATE_SOURCES_JOB_NAME: &str = "private-sources";
pub const PRIVATE_SOURCES_JOB: JobId = JobId::from_static(PRIVATE_SOURCES_JOB_NAME);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrivateProducer {
    pub sources: PrivateSources,
    pub recipients: Vec<JobId>,
    pub assets: Vec<ReleaseAsset>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HandoffStep {
    Keygen,
    Key,
    Open {
        job_key: JobId,
        signing_public_key: String,
        assets: Vec<ReleaseAsset>,
    },
}
