// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

pub mod archive;
mod elf;
mod error;
mod manifest;
mod preview;
mod preview_select;
mod verify;

use std::collections::BTreeMap;

use serde::Deserialize;
use velnor_release::homebrew::{
    Archive, Decision, Existing, FormulaVersion, ReleaseFacts, decide, render_formula,
};
use velnor_release::{Channel, FormulaConfig, SourceRepo, TapRepo};

pub use self::archive::{ArchiveError, Limits};
pub use self::elf::ElfError;
pub use self::error::UpdateError;
use self::verify::Lookup;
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
    releases
        .iter()
        .filter(|release| is_candidate(formula, release))
        .filter_map(|release| Some((formula.tag.version_of(&release.tag_name)?, release)))
        .max_by_key(|(version, _)| *version)
        .map(|(_, release)| release)
}

fn is_candidate(formula: &FormulaConfig, release: &ApiRelease) -> bool {
    !release.draft
        && release.prerelease == (formula.channel == Channel::Preview)
        && formula.tag.version_of(&release.tag_name).is_some()
}

fn requested(
    formula: &FormulaConfig,
    source: &dyn TapSource,
    tag: &str,
) -> Result<ApiRelease, UpdateError> {
    let release = source.release(&formula.source, tag)?;
    if release.tag_name != tag {
        return Err(UpdateError::ReleaseTagDiffers {
            requested: tag.to_owned(),
            found: release.tag_name,
        });
    }
    let repo = formula.source.to_string();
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
    if formula.tag.version_of(tag).is_none() {
        return Err(UpdateError::ReleaseTagMismatchesForm {
            formula: formula.name.to_string(),
            source: repo,
            tag: tag.to_owned(),
        });
    }
    Ok(release)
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
    let release = match mode {
        UpdateMode::Schedule => {
            let releases = source.releases(&formula.source)?;
            match select_release(formula, &releases) {
                Some(release) => release.clone(),
                None => return Ok(UpdateReport::of(Outcome::NoMatchingRelease)),
            }
        }
        UpdateMode::Dispatch(tag) | UpdateMode::Verify(tag) => requested(formula, source, tag)?,
    };
    let tag = release.tag_name.as_str();
    let stable_version =
        formula
            .tag
            .version_of(tag)
            .ok_or_else(|| UpdateError::ReleaseTagMismatchesForm {
                formula: formula.name.to_string(),
                source: formula.source.to_string(),
                tag: tag.to_owned(),
            })?;
    let names = verify::expand(formula, Some(&stable_version))?;
    let located = match verify::locate(&release, &names)? {
        Lookup::Found(located) => located,
        Lookup::Missing(asset) if mode == UpdateMode::Schedule => {
            return Ok(UpdateReport::of(Outcome::SkippedMissingAsset {
                tag: tag.to_owned(),
                asset,
            }));
        }
        Lookup::Missing(asset) => {
            return Err(UpdateError::MissingAsset {
                tag: tag.to_owned(),
                asset,
            });
        }
    };
    let commit = source.tag_commit(&formula.source, tag)?;
    let fetched = verify::fetch(source, formula, &located, limits)?;
    let source_ref = format!("refs/tags/{tag}");
    verify::attest(verifier, formula, &fetched, &source_ref, &commit)?;
    verify::inspect(formula, &fetched, limits)?;
    let metadata = manifest::crate_metadata(source, &formula.source, &formula.manifest, &commit)?;
    let archives: BTreeMap<_, _> = fetched
        .into_iter()
        .map(|archive| {
            (
                archive.target,
                Archive {
                    name: archive.name,
                    sha256: archive.sha256,
                },
            )
        })
        .collect();
    let version = FormulaVersion::Stable(stable_version);
    let facts = ReleaseFacts {
        tag: tag.to_owned(),
        commit: commit.clone(),
        version: version.clone(),
        archives,
    };
    let text = render_formula(formula, tap, &facts, &metadata)?;
    let again = source.tag_commit(&formula.source, tag)?;
    if again != commit {
        return Err(UpdateError::TagMoved {
            tag: tag.to_owned(),
            first: commit,
            second: again,
        });
    }
    Ok(UpdateReport::of(
        match decide(existing, &text, formula, &version)? {
            Decision::Write => Outcome::Updated(Updated { text, version }),
            Decision::Unchanged => Outcome::Unchanged,
        },
    ))
}
