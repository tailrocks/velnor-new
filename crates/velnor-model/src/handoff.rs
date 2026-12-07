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

#[must_use]
pub fn first_duplicate(names: impl IntoIterator<Item = String>) -> Option<String> {
    let mut seen: Vec<String> = Vec::new();
    for name in names {
        let folded = name.to_lowercase();
        if seen.contains(&folded) {
            return Some(name);
        }
        seen.push(folded);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::first_duplicate;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn two_jobs_whose_names_can_be_equal_are_found_without_regard_to_case() {
        assert_eq!(
            first_duplicate(names(&["Rust test", "Lint", "rust TEST"])),
            Some("rust TEST".to_owned())
        );
        assert_eq!(first_duplicate(names(&["Rust test", "Lint"])), None);
    }
}
