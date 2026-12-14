// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

pub mod archive;
mod cask;
pub mod cask_archive;
mod dmg;
mod elf;
mod error;
mod manifest;
mod plist;
mod preview;
mod preview_select;
mod target;
mod verify;

use std::collections::BTreeMap;

use serde::Deserialize;
use velnor_release::homebrew::{
    Archive, Decision, Existing, FormulaVersion, ReleaseFacts, decide, render_formula,
};
use velnor_release::{Channel, FormulaConfig, HomebrewKind, SourceRepo, TapRepo};

pub use self::archive::{ArchiveError, Limits};
pub use self::cask::update_cask;
pub use self::elf::ElfError;
pub use self::error::UpdateError;
use self::target::{HomebrewSpec, spec_channel, spec_name};
use self::verify::{Fetched, Lookup};
use crate::error::CiError;

#[derive(Debug, Clone, Deserialize)]
pub struct ApiAsset {
    pub id: u64,
    pub name: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ApiRelease {
    pub tag_name: String,
    pub name: Option<String>,
    pub draft: bool,
    pub prerelease: bool,
    pub assets: Vec<ApiAsset>,
}

pub trait TapSource {
    fn releases(&self, source: &SourceRepo) -> Result<Vec<ApiRelease>, CiError>;
    fn release(&self, source: &SourceRepo, tag: &str) -> Result<ApiRelease, CiError>;
    fn default_branch(&self, source: &SourceRepo) -> Result<String, CiError>;
    fn tag_commit(&self, source: &SourceRepo, tag: &str) -> Result<String, CiError>;
    fn asset(&self, source: &SourceRepo, id: u64, limit: u64) -> Result<Vec<u8>, CiError>;
    fn file_at(
        &self,
        source: &SourceRepo,
        path: &str,
        commit: &str,
    ) -> Result<Option<String>, CiError>;
}

pub trait AttestationVerifier {
    fn verify(
        &self,
        name: &str,
        bytes: &[u8],
        source: &SourceRepo,
        signer: &str,
        source_ref: &str,
        commit: &str,
    ) -> Result<(), CiError>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateMode<'a> {
    Schedule,
    Dispatch(&'a str),
    Verify(&'a str),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Updated {
    pub text: String,
    pub version: FormulaVersion,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Updated(Updated),
    Unchanged,
    NoMatchingRelease,
    SkippedMissingAsset { tag: String, asset: String },
    Skipped,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateReport {
    pub skips: Vec<String>,
    pub outcome: Outcome,
}

impl UpdateReport {
    fn of(outcome: Outcome) -> Self {
        Self {
            skips: Vec::new(),
            outcome,
        }
    }
}

#[must_use]
pub fn select_release<'a>(
    formula: &FormulaConfig,
    releases: &'a [ApiRelease],
) -> Option<&'a ApiRelease> {
    select_spec_release(formula, releases)
}

fn select_spec_release<'a, T: HomebrewSpec + ?Sized>(
    spec: &T,
    releases: &'a [ApiRelease],
) -> Option<&'a ApiRelease> {
    releases
        .iter()
        .filter(|release| is_candidate(spec, release))
        .filter_map(|release| Some((spec.tag_form().version_of(&release.tag_name)?, release)))
        .max_by_key(|(version, _)| *version)
        .map(|(_, release)| release)
}

fn is_candidate<T: HomebrewSpec + ?Sized>(spec: &T, release: &ApiRelease) -> bool {
    !release.draft
        && release.prerelease == (spec_channel(spec) == Channel::Preview)
        && spec.tag_form().version_of(&release.tag_name).is_some()
}

fn requested<T: HomebrewSpec + ?Sized>(
    spec: &T,
    source: &dyn TapSource,
    tag: &str,
) -> Result<ApiRelease, UpdateError> {
    let release = source.release(spec.source_repo(), tag)?;
    if release.tag_name != tag {
        return Err(UpdateError::ReleaseTagDiffers {
            requested: tag.to_owned(),
            found: release.tag_name,
        });
    }
    let repo = spec.source_repo().to_string();
    if release.draft {
        return Err(UpdateError::ReleaseIsDraft {
            source: repo,
            tag: tag.to_owned(),
        });
    }
    if release.prerelease {
        return Err(UpdateError::ReleaseIsPrerelease {
            source: repo,
            tag: tag.to_owned(),
        });
    }
    if spec.tag_form().version_of(tag).is_none() {
        return Err(UpdateError::ReleaseTagMismatchesForm {
            formula: spec_name(spec).to_string(),
            source: repo,
            tag: tag.to_owned(),
        });
    }
    Ok(release)
}

struct ReadyStable {
    commit: String,
    fetched: Vec<Fetched>,
    facts: ReleaseFacts,
}

enum PreparedStable {
    Report(UpdateReport),
    Ready(ReadyStable),
}

fn prepare_stable<T: HomebrewSpec + ?Sized>(
    spec: &T,
    mode: UpdateMode<'_>,
    source: &dyn TapSource,
    verifier: &dyn AttestationVerifier,
    limits: &Limits,
) -> Result<PreparedStable, UpdateError> {
    let release = match mode {
        UpdateMode::Schedule => {
            let releases = source.releases(spec.source_repo())?;
            match select_spec_release(spec, &releases) {
                Some(release) => release.clone(),
                None => {
                    return Ok(PreparedStable::Report(UpdateReport::of(
                        Outcome::NoMatchingRelease,
                    )));
                }
            }
        }
        UpdateMode::Dispatch(tag) | UpdateMode::Verify(tag) => requested(spec, source, tag)?,
    };
    let tag = release.tag_name.as_str();
    let stable_version =
        spec.tag_form()
            .version_of(tag)
            .ok_or_else(|| UpdateError::ReleaseTagMismatchesForm {
                formula: spec_name(spec).to_string(),
                source: spec.source_repo().to_string(),
                tag: tag.to_owned(),
            })?;
    let names = verify::expand(spec, Some(&stable_version))?;
    let located = match verify::locate(&release, &names)? {
        Lookup::Found(located) => located,
        Lookup::Missing(asset) if mode == UpdateMode::Schedule => {
            return Ok(PreparedStable::Report(UpdateReport::of(
                Outcome::SkippedMissingAsset {
                    tag: tag.to_owned(),
                    asset,
                },
            )));
        }
        Lookup::Missing(asset) => {
            return Err(UpdateError::MissingAsset {
                tag: tag.to_owned(),
                asset,
            });
        }
    };
    let commit = source.tag_commit(spec.source_repo(), tag)?;
    let fetched = verify::fetch(source, spec, &located, limits)?;
    let source_ref = format!("refs/tags/{tag}");
    verify::attest(verifier, spec, &fetched, &source_ref, &commit)?;
    let archives: BTreeMap<_, _> = fetched
        .iter()
        .map(|archive| {
            (
                archive.target,
                Archive {
                    name: archive.name.clone(),
                    sha256: archive.sha256.clone(),
                },
            )
        })
        .collect();
    let version = FormulaVersion::Stable(stable_version);
    let facts = ReleaseFacts {
        tag: tag.to_owned(),
        commit: commit.clone(),
        version,
        archives,
    };
    Ok(PreparedStable::Ready(ReadyStable {
        commit,
        fetched,
        facts,
    }))
}

pub fn update_formula(
    formula: &FormulaConfig,
    tap: &TapRepo,
    mode: UpdateMode<'_>,
    existing: &Existing,
    source: &dyn TapSource,
    verifier: &dyn AttestationVerifier,
    limits: &Limits,
) -> Result<UpdateReport, UpdateError> {
    if formula.channel == Channel::Preview {
        return preview::update_preview(formula, tap, mode, existing, source, verifier, limits);
    }
    let prepared = match prepare_stable(formula, mode, source, verifier, limits)? {
        PreparedStable::Report(report) => return Ok(report),
        PreparedStable::Ready(ready) => ready,
    };
    verify::inspect(formula, &prepared.fetched, limits)?;
    let metadata =
        manifest::crate_metadata(source, &formula.source, &formula.manifest, &prepared.commit)?;
    let text = render_formula(formula, tap, &prepared.facts, &metadata)?;
    let again = source.tag_commit(&formula.source, &prepared.facts.tag)?;
    if again != prepared.commit {
        return Err(UpdateError::TagMoved {
            kind: HomebrewKind::Formula,
            tag: prepared.facts.tag,
            first: prepared.commit,
            second: again,
        });
    }
    Ok(UpdateReport::of(
        match decide(existing, &text, formula, &prepared.facts.version)? {
            Decision::Write => Outcome::Updated(Updated {
                text,
                version: prepared.facts.version,
            }),
            Decision::Unchanged => Outcome::Unchanged,
        },
    ))
}
