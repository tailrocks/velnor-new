// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::cell::RefCell;
use std::collections::BTreeMap;

use velnor_ci::error::CiError;
use velnor_ci::homebrew::{ApiRelease, AttestationVerifier, TapSource};
use velnor_release::SourceRepo;

pub(crate) fn none<T: std::fmt::Debug>(items: impl AsRef<[T]>) {
    let items = items.as_ref();
    assert_eq!(items.len(), 0, "{items:?}");
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Call {
    Releases,
    Release(String),
    DefaultBranch,
    TagCommit(String),
    Asset { id: u64, limit: u64 },
    File(String),
}

pub(crate) struct FakeSource {
    pub(crate) releases: Vec<ApiRelease>,
    pub(crate) default_branch: String,
    pub(crate) assets: BTreeMap<u64, Vec<u8>>,
    pub(crate) files: BTreeMap<String, String>,
    pub(crate) commits: Vec<String>,
    pub(crate) answer_as: Option<String>,
    pub(crate) calls: RefCell<Vec<Call>>,
}

impl FakeSource {
    pub(crate) fn calls(&self) -> Vec<Call> {
        self.calls.borrow().clone()
    }

    pub(crate) fn requests_beyond_the_listing(&self) -> usize {
        self.calls()
            .iter()
            .filter(|call| !matches!(call, Call::Releases | Call::Release(_)))
            .count()
    }

    pub(crate) fn asset_requests(&self) -> Vec<(u64, u64)> {
        self.calls()
            .into_iter()
            .filter_map(|call| match call {
                Call::Asset { id, limit } => Some((id, limit)),
                _ => None,
            })
            .collect()
    }

    pub(crate) fn tag_requests(&self) -> usize {
        self.calls()
            .iter()
            .filter(|call| matches!(call, Call::TagCommit(_)))
            .count()
    }

    pub(crate) fn file_requests(&self) -> Vec<String> {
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

    fn default_branch(&self, _source: &SourceRepo) -> Result<String, CiError> {
        self.calls.borrow_mut().push(Call::DefaultBranch);
        Ok(self.default_branch.clone())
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
pub(crate) struct Verified {
    pub(crate) name: String,
    pub(crate) source: String,
    pub(crate) signer: String,
    pub(crate) source_ref: String,
    pub(crate) commit: String,
}

#[derive(Default)]
pub(crate) struct FakeVerifier {
    pub(crate) reject: Option<String>,
    pub(crate) trusted_ref: Option<String>,
    pub(crate) trusted_commit: Option<String>,
    pub(crate) seen: RefCell<Vec<Verified>>,
}

impl FakeVerifier {
    pub(crate) fn names(&self) -> Vec<String> {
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
        source_ref: &str,
        commit: &str,
    ) -> Result<(), CiError> {
        self.seen.borrow_mut().push(Verified {
            name: name.to_owned(),
            source: source.to_string(),
            signer: signer.to_owned(),
            source_ref: source_ref.to_owned(),
            commit: commit.to_owned(),
        });
        let rejected = self.reject.as_deref() == Some(name);
        let wrong_ref = self
            .trusted_ref
            .as_deref()
            .is_some_and(|trusted| trusted != source_ref);
        let untrusted = self
            .trusted_commit
            .as_deref()
            .is_some_and(|trusted| trusted != commit);
        if rejected || wrong_ref || untrusted {
            Err(CiError::new("no matching attestation"))
        } else {
            Ok(())
        }
    }
}
