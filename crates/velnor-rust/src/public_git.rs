// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::GitRepository;

use crate::cargo_lock::CargoLock;
use crate::lock::LockError;

const PUBLIC_REGISTRIES: [&str; 2] = [
    "registry+https://github.com/rust-lang/crates.io-index",
    "sparse+https://index.crates.io/",
];
const GITHUB_PREFIX: &str = "git+https://github.com/";
const COMMIT_LENGTH: usize = 40;

pub(crate) struct PinnedGithub<'a> {
    pub(crate) owner: &'a str,
    pub(crate) name: &'a str,
    pub(crate) commit: &'a str,
}

pub(crate) fn is_public_registry(source: &str) -> bool {
    PUBLIC_REGISTRIES.contains(&source)
}

pub(crate) fn pinned_github(source: &str) -> Option<PinnedGithub<'_>> {
    let (location, commit) = source.strip_prefix(GITHUB_PREFIX)?.split_once('#')?;
    if commit.len() != COMMIT_LENGTH
        || !commit
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    {
        return None;
    }
    let path = location.split_once('?').map_or(location, |(path, _)| path);
    let (owner, name) = path.split_once('/')?;
    let name = name.strip_suffix(".git").unwrap_or(name);
    (slug(owner) && slug(name)).then_some(PinnedGithub {
        owner,
        name,
        commit,
    })
}

pub(crate) fn slug(text: &str) -> bool {
    !text.is_empty()
        && !text.starts_with('.')
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinnedGit {
    pub repository: GitRepository,
    pub commits: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LockAdmission {
    Public,
    Refused,
    ProbeGithub(Vec<PinnedGit>),
}

pub fn lock_admission(text: &str) -> Result<LockAdmission, LockError> {
    let lock = CargoLock::parse(text)?;
    if lock.patch.is_some() {
        return Ok(LockAdmission::Refused);
    }
    let mut repositories: Vec<PinnedGit> = Vec::new();
    for package in &lock.packages {
        let Some(source) = package.source.as_deref() else {
            continue;
        };
        if is_public_registry(source) {
            continue;
        }
        let Some(git) = pinned_github(source) else {
            return Ok(LockAdmission::Refused);
        };
        let known = repositories
            .iter_mut()
            .find(|known| known.repository.matches(git.owner, git.name));
        match known {
            Some(known) if known.commits.iter().any(|commit| commit == git.commit) => {}
            Some(known) => known.commits.push(git.commit.to_owned()),
            None => repositories.push(PinnedGit {
                repository: GitRepository {
                    owner: git.owner.to_owned(),
                    name: git.name.to_owned(),
                },
                commits: vec![git.commit.to_owned()],
            }),
        }
    }
    repositories.sort_by(|a, b| a.repository.cmp(&b.repository));
    for known in &mut repositories {
        known.commits.sort();
    }
    Ok(if repositories.is_empty() {
        LockAdmission::Public
    } else {
        LockAdmission::ProbeGithub(repositories)
    })
}

pub fn merge_pinned(all: &mut Vec<PinnedGit>, more: Vec<PinnedGit>) {
    for pinned in more {
        match all.iter_mut().find(|known| {
            known
                .repository
                .matches(&pinned.repository.owner, &pinned.repository.name)
        }) {
            Some(known) => {
                for commit in pinned.commits {
                    if !known.commits.contains(&commit) {
                        known.commits.push(commit);
                    }
                }
            }
            None => all.push(pinned),
        }
    }
}
