// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde::Deserialize;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullIdentity {
    number: u64,
    base_repository: String,
    base_sha: String,
    head_repository: String,
}

pub fn null_as_empty<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Ok(Option::<Vec<T>>::deserialize(deserializer)?.unwrap_or_default())
}

#[derive(Debug, Deserialize)]
pub struct Repository {
    pub full_name: String,
}

#[derive(Debug, Deserialize)]
pub struct Linked {
    pub(crate) number: u64,
    base: Option<LinkedBase>,
}

#[derive(Debug, Deserialize)]
struct LinkedBase {
    #[serde(rename = "ref")]
    reference: Option<String>,
    sha: String,
    repo: Option<LinkedRepository>,
}

#[derive(Debug, Deserialize)]
struct LinkedRepository {
    url: String,
}

impl Linked {
    pub(crate) fn base_ref(&self) -> Option<&str> {
        self.base.as_ref()?.reference.as_deref()
    }
}

fn repository_of(url: &str) -> Option<&str> {
    let trimmed = url.trim_end_matches('/');
    let mut parts = trimmed.rsplitn(3, '/');
    let (name, owner, route) = (parts.next()?, parts.next()?, parts.next()?);
    (route.ends_with("/repos") && !owner.is_empty() && !name.is_empty())
        .then(|| &trimmed[trimmed.len() - owner.len() - 1 - name.len()..])
}

impl PullIdentity {
    #[must_use]
    pub fn new(number: u64, base_repository: &str, base_sha: &str, head_repository: &str) -> Self {
        Self {
            number,
            base_repository: base_repository.to_owned(),
            base_sha: base_sha.to_ascii_lowercase(),
            head_repository: head_repository.to_owned(),
        }
    }

    pub(crate) fn owns(&self, linked: &[Linked], head_repository: Option<&Repository>) -> bool {
        head_repository.is_some_and(|repo| {
            repo.full_name
                .trim()
                .eq_ignore_ascii_case(&self.head_repository)
        }) && matches!(linked, [pull] if pull.number == self.number
        && pull.base.as_ref().is_some_and(|base| {
            base.sha.eq_ignore_ascii_case(&self.base_sha)
                && base
                    .repo
                    .as_ref()
                    .and_then(|repo| repository_of(&repo.url))
                    .is_some_and(|name| name.eq_ignore_ascii_case(&self.base_repository))
        }))
    }

    pub(crate) fn is_foreign(
        &self,
        linked: &[Linked],
        head_repository: Option<&Repository>,
    ) -> bool {
        matches!(linked, [pull] if pull.number != self.number)
            || head_repository.is_some_and(|repo| {
                let name = repo.full_name.trim();
                !name.is_empty() && !name.eq_ignore_ascii_case(&self.head_repository)
            })
    }
}
