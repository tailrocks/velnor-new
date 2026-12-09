// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value;

use crate::image_publish::pins::Revision;

pub(super) const SLSA: &str = "https://slsa.dev/provenance/v1";
pub(super) const SPDX: &str = "https://spdx.dev/Document";
const STATEMENT_TYPE: &str = "https://in-toto.io/Statement/v1";
const REVISION_ARG: &str = "label:org.opencontainers.image.revision";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Predicate {
    Provenance,
    Sbom,
}

impl Predicate {
    pub(super) fn from_url(url: &str) -> Option<Self> {
        match url {
            SLSA => Some(Self::Provenance),
            SPDX => Some(Self::Sbom),
            _ => None,
        }
    }

    pub(super) const fn url(self) -> &'static str {
        match self {
            Self::Provenance => SLSA,
            Self::Sbom => SPDX,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Named(Vec<Option<String>>);

impl Named {
    fn new(digests: Vec<Option<String>>) -> Option<Self> {
        (!digests.is_empty()).then_some(Self(digests))
    }

    fn all_name(&self, runtime_hex: &str) -> bool {
        self.0
            .iter()
            .all(|digest| digest.as_deref() == Some(runtime_hex))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Subject {
    Unnamed,
    Named(Named),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Statement {
    pub(super) predicate: Predicate,
    pub(super) subject: Subject,
    pub(super) source_revision: Option<Revision>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Refusal {
    Incorrect,
    OtherImage,
    Revision,
    UnboundSbom,
}

impl Refusal {
    pub(super) const fn message(self) -> &'static str {
        match self {
            Self::Incorrect => "OCI attestation statement is incorrect.",
            Self::OtherImage => "OCI attestation statement names another image.",
            Self::Revision => "OCI provenance revision is not the source commit.",
            Self::UnboundSbom => "OCI SBOM attestation is not bound to the source commit.",
        }
    }
}

fn subject_of(value: &Value) -> Result<Subject, Refusal> {
    let Some(entries) = value.as_array() else {
        return Err(Refusal::Incorrect);
    };
    let digests = entries
        .iter()
        .map(|entry| entry["digest"]["sha256"].as_str().map(str::to_owned))
        .collect();
    Ok(Named::new(digests).map_or(Subject::Unnamed, Subject::Named))
}

fn revision_of(predicate: &Value) -> Option<Revision> {
    predicate["buildDefinition"]["externalParameters"]["request"]["args"][REVISION_ARG]
        .as_str()
        .and_then(|text| Revision::parse(text).ok())
}

impl Statement {
    fn names_another(&self, runtime_hex: &str) -> bool {
        match &self.subject {
            Subject::Unnamed => false,
            Subject::Named(named) => !named.all_name(runtime_hex),
        }
    }

    pub(super) fn parse(body: &Value, annotated: Predicate) -> Result<Self, Refusal> {
        if body["_type"] != STATEMENT_TYPE || body["predicateType"] != annotated.url() {
            return Err(Refusal::Incorrect);
        }
        let source_revision = match annotated {
            Predicate::Provenance => revision_of(&body["predicate"]),
            Predicate::Sbom => None,
        };
        Ok(Self {
            predicate: annotated,
            subject: subject_of(&body["subject"])?,
            source_revision,
        })
    }
}

pub(super) fn judge(
    statements: &[Statement],
    runtime_hex: &str,
    revision: &Revision,
) -> Result<(), Refusal> {
    if statements
        .iter()
        .any(|statement| statement.names_another(runtime_hex))
    {
        return Err(Refusal::OtherImage);
    }
    let mut provenance = statements
        .iter()
        .filter(|statement| statement.predicate == Predicate::Provenance)
        .peekable();
    let bound = provenance.peek().is_some();
    if provenance.any(|statement| statement.source_revision.as_ref() != Some(revision)) {
        return Err(Refusal::Revision);
    }
    let sbom = statements
        .iter()
        .any(|statement| statement.predicate == Predicate::Sbom);
    if sbom && !bound {
        return Err(Refusal::UnboundSbom);
    }
    Ok(())
}

pub(super) fn names_runtime_manifest(
    subject: &Value,
    runtime_digest: &str,
    runtime_size: u64,
) -> bool {
    subject["digest"].as_str() == Some(runtime_digest)
        && subject["size"].as_u64() == Some(runtime_size)
}

#[cfg(test)]
mod tests;
