// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::cell::RefCell;
use std::collections::BTreeMap;

use velnor_ci::error::CiError;
use velnor_ci::homebrew::{ApiRelease, AttestationVerifier, TapSource};
use velnor_release::SourceRepo;

pub(super) fn none<T: std::fmt::Debug>(items: impl AsRef<[T]>) {
    let items = items.as_ref();
    assert_eq!(items.len(), 0, "{items:?}");
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Call {
    Releases,
    Release(String),
    TagCommit(String),
    Asset { id: u64, limit: u64 },
    File(String),
}

pub(super) struct FakeSource {
    pub(super) releases: Vec<ApiRelease>,
    pub(super) assets: BTreeMap<u64, Vec<u8>>,
    pub(super) files: BTreeMap<String, String>,
    pub(super) commits: Vec<String>,
    pub(super) answer_as: Option<String>,
    pub(super) calls: RefCell<Vec<Call>>,
}

impl FakeSource {
    pub(super) fn calls(&self) -> Vec<Call> {
        self.calls.borrow().clone()
    }

    pub(super) fn requests_beyond_the_listing(&self) -> usize {
        self.calls()
            .iter()
            .filter(|call| !matches!(call, Call::Releases | Call::Release(_)))
            .count()
    }

    pub(super) fn asset_requests(&self) -> Vec<(u64, u64)> {
        self.calls()
            .into_iter()
            .filter_map(|call| match call {
                Call::Asset { id, limit } => Some((id, limit)),
                _ => None,
            })
            .collect()
    }

    pub(super) fn tag_requests(&self) -> usize {
        self.calls()
            .iter()
            .filter(|call| matches!(call, Call::TagCommit(_)))
            .count()
    }

    pub(super) fn file_requests(&self) -> Vec<String> {
        self.calls()
            .into_iter()
            .filter_map(|call| match call {
                Call::File(path) => Some(path),
                _ => None,
            })
            .collect()
    }
}

impl TapSource for FakeSource {
    fn releases(&self, _source: &SourceRepo) -> Result<Vec<ApiRelease>, CiError> {
        self.calls.borrow_mut().push(Call::Releases);
        Ok(self.releases.clone())
    }

    fn release(&self, _source: &SourceRepo, tag: &str) -> Result<ApiRelease, CiError> {
        self.calls.borrow_mut().push(Call::Release(tag.to_owned()));
        let mut release = self
            .releases
            .iter()
            .find(|release| release.tag_name == tag)
            .cloned()
            .ok_or_else(|| CiError::missing("no such release"))?;
        if let Some(other) = &self.answer_as {
            release.tag_name.clone_from(other);
        }
        Ok(release)
    }

    fn tag_commit(&self, _source: &SourceRepo, tag: &str) -> Result<String, CiError> {
        let mut calls = self.calls.borrow_mut();
        let seen = calls
            .iter()
            .filter(|call| matches!(call, Call::TagCommit(_)))
            .count();
        calls.push(Call::TagCommit(tag.to_owned()));
        self.commits
            .get(seen)
            .or_else(|| self.commits.last())
            .cloned()
            .ok_or_else(|| CiError::new("no commit"))
    }

    fn asset(&self, _source: &SourceRepo, id: u64, limit: u64) -> Result<Vec<u8>, CiError> {
        self.calls.borrow_mut().push(Call::Asset { id, limit });
        let bytes = self
            .assets
            .get(&id)
            .ok_or_else(|| CiError::missing("no such asset"))?;
        if bytes.len() as u64 > limit {
            return Err(CiError::new("response is larger than the limit"));
        }
        Ok(bytes.clone())
    }

    fn file_at(
        &self,
        _source: &SourceRepo,
        path: &str,
        _commit: &str,
    ) -> Result<Option<String>, CiError> {
        self.calls.borrow_mut().push(Call::File(path.to_owned()));
        Ok(self.files.get(path).cloned())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Verified {
    pub(super) name: String,
    pub(super) source: String,
    pub(super) signer: String,
    pub(super) tag: String,
    pub(super) commit: String,
}

#[derive(Default)]
pub(super) struct FakeVerifier {
    pub(super) reject: Option<String>,
    pub(super) trusted_commit: Option<String>,
    pub(super) seen: RefCell<Vec<Verified>>,
}

impl FakeVerifier {
    pub(super) fn names(&self) -> Vec<String> {
        self.seen
            .borrow()
            .iter()
            .map(|seen| seen.name.clone())
            .collect()
    }
}

impl AttestationVerifier for FakeVerifier {
    fn verify(
        &self,
        name: &str,
        _bytes: &[u8],
        source: &SourceRepo,
        signer: &str,
        tag: &str,
        commit: &str,
    ) -> Result<(), CiError> {
        self.seen.borrow_mut().push(Verified {
            name: name.to_owned(),
            source: source.to_string(),
            signer: signer.to_owned(),
            tag: tag.to_owned(),
            commit: commit.to_owned(),
        });
        let rejected = self.reject.as_deref() == Some(name);
        let untrusted = self
            .trusted_commit
            .as_deref()
            .is_some_and(|trusted| trusted != commit);
        if rejected || untrusted {
            Err(CiError::new("no matching attestation"))
        } else {
            Ok(())
        }
    }
}
