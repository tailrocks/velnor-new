// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_release::{Channel, PreviewVersion};

use super::target::{HomebrewSpec, spec_channel, spec_name};
use super::verify::{self, COMMIT_ASSET, LocatedPreview, Lookup, Names, VERSION_ASSET};
use super::{ApiRelease, AttestationVerifier, TapSource, UpdateError};
use crate::escape::inert;

const VERSION_LIMIT: u64 = 128;
const COMMIT_LIMIT: u64 = 64;

pub(super) struct SelectedCandidate {
    pub(super) release: ApiRelease,
    pub(super) located: LocatedPreview,
    pub(super) commit: String,
    pub(super) version: PreviewVersion,
}

pub(super) enum SchedulePick {
    NoMatching,
    AllSkipped(Vec<String>),
    Selected {
        skips: Vec<String>,
        winner: Box<SelectedCandidate>,
        source_ref: String,
    },
}

pub(super) fn parse_single_line(bytes: &[u8]) -> Option<&str> {
    let text = std::str::from_utf8(bytes).ok()?;
    let line = text.strip_suffix('\n').unwrap_or(text);
    (!line.contains(['\n', '\r'])).then_some(line)
}

pub(super) fn resolved_commit<T: HomebrewSpec + ?Sized>(
    spec: &T,
    source: &dyn TapSource,
    tag: &str,
) -> Result<String, UpdateError> {
    let expected =
        spec.tag_form()
            .commit_of(tag)
            .ok_or_else(|| UpdateError::ReleaseTagMismatchesForm {
                formula: spec_name(spec).to_string(),
                source: spec.source_repo().to_string(),
                tag: tag.to_owned(),
            })?;
    let found = source.tag_commit(spec.source_repo(), tag)?;
    if found != expected {
        return Err(UpdateError::PreviewTagWrongCommit {
            source: spec.source_repo().to_string(),
            tag: tag.to_owned(),
            expected: expected.to_owned(),
            found,
        });
    }
    Ok(found)
}

pub(super) fn attest_asset<T: HomebrewSpec + ?Sized>(
    verifier: &dyn AttestationVerifier,
    spec: &T,
    name: &str,
    bytes: &[u8],
    source_ref: &str,
    commit: &str,
) -> Result<(), UpdateError> {
    verifier
        .verify(
            name,
            bytes,
            spec.source_repo(),
            spec.signer(),
            source_ref,
            commit,
        )
        .map_err(|failure| UpdateError::Attestation {
            archive: name.to_owned(),
            failure,
        })
}

pub(super) fn verify_version_asset<T: HomebrewSpec + ?Sized>(
    spec: &T,
    source: &dyn TapSource,
    verifier: &dyn AttestationVerifier,
    tag: &str,
    asset_id: u64,
    source_ref: &str,
    commit: &str,
) -> Result<PreviewVersion, UpdateError> {
    let bytes = source.asset(spec.source_repo(), asset_id, VERSION_LIMIT)?;
    attest_asset(verifier, spec, VERSION_ASSET, &bytes, source_ref, commit)?;
    let invalid = || UpdateError::PreviewVersionAsset {
        tag: tag.to_owned(),
        detail: inert(&String::from_utf8_lossy(&bytes)),
    };
    let line = parse_single_line(&bytes).ok_or_else(invalid)?;
    let version = PreviewVersion::parse(line).map_err(|_| invalid())?;
    if !version.is_of(commit) {
        return Err(invalid());
    }
    Ok(version)
}

pub(super) fn verify_commit_asset<T: HomebrewSpec + ?Sized>(
    spec: &T,
    source: &dyn TapSource,
    verifier: &dyn AttestationVerifier,
    tag: &str,
    asset_id: u64,
    source_ref: &str,
    commit: &str,
) -> Result<(), UpdateError> {
    let bytes = source.asset(spec.source_repo(), asset_id, COMMIT_LIMIT)?;
    attest_asset(verifier, spec, COMMIT_ASSET, &bytes, source_ref, commit)?;
    let line = parse_single_line(&bytes);
    if line == Some(commit) {
        return Ok(());
    }
    let lossy = String::from_utf8_lossy(&bytes);
    let found = inert(line.unwrap_or(lossy.as_ref()));
    Err(UpdateError::PreviewCommitMismatch {
        tag: tag.to_owned(),
        found,
        expected: commit.to_owned(),
    })
}

pub(super) fn check_title(
    release: &ApiRelease,
    version: &PreviewVersion,
) -> Result<(), UpdateError> {
    let expected = version.to_string();
    if release.name.as_deref() == Some(expected.as_str()) {
        return Ok(());
    }
    let name = match &release.name {
        Some(title) => format!("{:?}", inert(title)),
        None => "nothing".to_owned(),
    };
    Err(UpdateError::PreviewTitleMismatch {
        tag: release.tag_name.clone(),
        name,
        version: expected,
    })
}

pub(super) fn requested_preview<T: HomebrewSpec + ?Sized>(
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
    if spec_channel(spec) == Channel::Preview && !release.prerelease {
        return Err(UpdateError::ReleaseIsNotPrerelease {
            source: repo,
            tag: tag.to_owned(),
        });
    }
    if spec.tag_form().commit_of(tag).is_none() {
        return Err(UpdateError::ReleaseTagMismatchesForm {
            formula: spec_name(spec).to_string(),
            source: repo,
            tag: tag.to_owned(),
        });
    }
    Ok(release)
}

pub(super) fn pick_schedule<T: HomebrewSpec + ?Sized>(
    spec: &T,
    names: &Names,
    source: &dyn TapSource,
    verifier: &dyn AttestationVerifier,
) -> Result<SchedulePick, UpdateError> {
    let releases = source.releases(spec.source_repo())?;
    let matching: Vec<ApiRelease> = releases
        .into_iter()
        .filter(|release| {
            !release.draft
                && release.prerelease
                && spec.tag_form().commit_of(&release.tag_name).is_some()
        })
        .collect();
    if matching.is_empty() {
        return Ok(SchedulePick::NoMatching);
    }
    let mut skips = Vec::new();
    let mut complete = Vec::new();
    for release in matching {
        match verify::locate_preview(&release, names)? {
            Lookup::Found(located) => complete.push((release, located)),
            Lookup::Missing(asset) => {
                skips.push(format!(
                    "skip {} {}: missing {asset}",
                    spec_name(spec),
                    release.tag_name
                ));
            }
        }
    }
    if complete.is_empty() {
        return Ok(SchedulePick::AllSkipped(skips));
    }
    let default_branch = source.default_branch(spec.source_repo())?;
    let source_ref = format!("refs/heads/{default_branch}");
    let mut evaluated = Vec::with_capacity(complete.len());
    for (release, located) in complete {
        let commit = resolved_commit(spec, source, &release.tag_name)?;
        let version = verify_version_asset(
            spec,
            source,
            verifier,
            &release.tag_name,
            located.version,
            &source_ref,
            &commit,
        )?;
        evaluated.push(SelectedCandidate {
            release,
            located,
            commit,
            version,
        });
    }
    let winner = max_unique_candidate(&spec.source_repo().to_string(), evaluated)?;
    Ok(SchedulePick::Selected {
        skips,
        winner: Box::new(winner),
        source_ref,
    })
}

fn max_unique_candidate(
    repo: &str,
    mut candidates: Vec<SelectedCandidate>,
) -> Result<SelectedCandidate, UpdateError> {
    let max_idx = candidates
        .iter()
        .enumerate()
        .max_by(|(_, a), (_, b)| a.version.order_key().cmp(&b.version.order_key()))
        .map(|(index, _)| index)
        .ok_or_else(|| UpdateError::Ci(crate::error::CiError::new("no preview candidates")))?;
    let max_base = *candidates[max_idx].version.base();
    let max_count = candidates[max_idx].version.count();
    let tied: Vec<&str> = candidates
        .iter()
        .filter(|item| item.version.order_key() == (&max_base, max_count))
        .map(|item| item.release.tag_name.as_str())
        .collect();
    if tied.len() > 1 {
        let mut sorted = tied;
        sorted.sort_unstable();
        return Err(UpdateError::PreviewVersionTie {
            first: sorted[0].to_owned(),
            second: sorted[1].to_owned(),
            source: repo.to_owned(),
            base: max_base,
            count: max_count,
        });
    }
    Ok(candidates.swap_remove(max_idx))
}
