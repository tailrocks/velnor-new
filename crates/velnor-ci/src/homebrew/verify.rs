// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};

use sha2::{Digest, Sha256};
use velnor_release::homebrew::{Version, expand_asset_template, looks_like_date_version};
use velnor_release::{FormulaConfig, ReleaseTarget, TagForm};

use super::archive::{self, Limits};
use super::elf;
use super::target::{HomebrewSpec, spec_name};
use super::{ApiRelease, AttestationVerifier, TapSource, UpdateError};
use crate::macho::{Expectation, MachoArch, check as check_macho, parse_minos};
use crate::publish::read_sums;

pub(super) const SUMS: &str = "SHA256SUMS";
pub(super) const VERSION_ASSET: &str = "VERSION";
pub(super) const COMMIT_ASSET: &str = "COMMIT";

pub(super) type Names = Vec<(ReleaseTarget, String)>;

pub(super) struct Located {
    pub(super) sums: u64,
    pub(super) archives: Vec<(ReleaseTarget, String, u64)>,
}

pub(super) struct LocatedPreview {
    pub(super) sums: u64,
    pub(super) version: u64,
    pub(super) commit: u64,
    pub(super) archives: Vec<(ReleaseTarget, String, u64)>,
}

pub(super) enum Lookup<T = Located> {
    Found(T),
    Missing(String),
}

pub(super) struct Fetched {
    pub(super) target: ReleaseTarget,
    pub(super) name: String,
    pub(super) bytes: Vec<u8>,
    pub(super) sha256: String,
}

pub(super) fn expand<T: HomebrewSpec + ?Sized>(
    spec: &T,
    version: Option<&Version>,
) -> Result<Names, UpdateError> {
    let name = spec_name(spec).to_string();
    let mut seen = BTreeSet::new();
    let mut names = Names::new();
    for (target, template) in spec.assets() {
        let expanded = match version {
            Some(version) => expand_asset_template(template, version),
            None => template.clone(),
        };
        if !spec.valid_asset(&expanded) {
            return Err(spec.invalid_asset_error(expanded));
        }
        if !seen.insert(expanded.clone()) {
            return Err(UpdateError::DuplicateExpandedAsset {
                kind: spec.target_kind(),
                formula: name,
                asset: expanded,
            });
        }
        let reads_version = matches!(spec.tag_form(), TagForm::V | TagForm::Bare);
        if reads_version && looks_like_date_version(&expanded) {
            return Err(UpdateError::DateVersionAsset {
                kind: spec.target_kind(),
                formula: name,
                asset: expanded,
            });
        }
        names.push((*target, expanded));
    }
    names.sort_by_key(|(target, _)| render_rank(*target));
    Ok(names)
}

fn render_rank(target: ReleaseTarget) -> u8 {
    match target {
        ReleaseTarget::MacosArm64 => 0,
        ReleaseTarget::MacosX64 => 1,
        ReleaseTarget::LinuxArm64 => 2,
        ReleaseTarget::LinuxX64 => 3,
    }
}

fn asset_ids(release: &ApiRelease) -> Result<BTreeMap<&str, u64>, UpdateError> {
    let mut ids: BTreeMap<&str, u64> = BTreeMap::new();
    for asset in &release.assets {
        if ids.insert(asset.name.as_str(), asset.id).is_some() {
            return Err(UpdateError::DuplicateReleaseAsset {
                asset: asset.name.clone(),
            });
        }
    }
    Ok(ids)
}

fn locate_archives(
    ids: &BTreeMap<&str, u64>,
    names: &Names,
) -> Result<Vec<(ReleaseTarget, String, u64)>, String> {
    let mut archives = Vec::with_capacity(names.len());
    for (target, name) in names {
        let Some(id) = ids.get(name.as_str()).copied() else {
            return Err(name.clone());
        };
        archives.push((*target, name.clone(), id));
    }
    Ok(archives)
}

pub(super) fn locate(release: &ApiRelease, names: &Names) -> Result<Lookup, UpdateError> {
    let ids = asset_ids(release)?;
    let Some(sums) = ids.get(SUMS).copied() else {
        return Ok(Lookup::Missing(SUMS.to_owned()));
    };
    match locate_archives(&ids, names) {
        Ok(archives) => Ok(Lookup::Found(Located { sums, archives })),
        Err(missing) => Ok(Lookup::Missing(missing)),
    }
}

pub(super) fn locate_preview(
    release: &ApiRelease,
    names: &Names,
) -> Result<Lookup<LocatedPreview>, UpdateError> {
    let ids = asset_ids(release)?;
    let Some(sums) = ids.get(SUMS).copied() else {
        return Ok(Lookup::Missing(SUMS.to_owned()));
    };
    let Some(version) = ids.get(VERSION_ASSET).copied() else {
        return Ok(Lookup::Missing(VERSION_ASSET.to_owned()));
    };
    let Some(commit) = ids.get(COMMIT_ASSET).copied() else {
        return Ok(Lookup::Missing(COMMIT_ASSET.to_owned()));
    };
    match locate_archives(&ids, names) {
        Ok(archives) => Ok(Lookup::Found(LocatedPreview {
            sums,
            version,
            commit,
            archives,
        })),
        Err(missing) => Ok(Lookup::Missing(missing)),
    }
}

pub(super) fn fetch_archives<T: HomebrewSpec + ?Sized>(
    source: &dyn TapSource,
    spec: &T,
    sums_bytes: &[u8],
    archives: &[(ReleaseTarget, String, u64)],
    limits: &Limits,
) -> Result<Vec<Fetched>, UpdateError> {
    let sums = read_sums(sums_bytes).map_err(UpdateError::InvalidSums)?;
    for (_, name, _) in archives {
        if !sums.contains_key(name) {
            return Err(UpdateError::MissingSumsRow {
                archive: name.clone(),
            });
        }
    }
    let mut fetched = Vec::with_capacity(archives.len());
    for (target, name, id) in archives {
        let bytes = source.asset(spec.source_repo(), *id, limits.download)?;
        let sha256 = hex(&Sha256::digest(&bytes));
        let expected = sums.get(name).cloned().unwrap_or_default();
        if sha256 != expected {
            return Err(UpdateError::DigestMismatch {
                archive: name.clone(),
                actual: sha256,
                expected,
            });
        }
        fetched.push(Fetched {
            target: *target,
            name: name.clone(),
            bytes,
            sha256: expected,
        });
    }
    Ok(fetched)
}

pub(super) fn fetch<T: HomebrewSpec + ?Sized>(
    source: &dyn TapSource,
    spec: &T,
    located: &Located,
    limits: &Limits,
) -> Result<Vec<Fetched>, UpdateError> {
    let sums_bytes = source.asset(spec.source_repo(), located.sums, limits.sums)?;
    fetch_archives(source, spec, &sums_bytes, &located.archives, limits)
}

pub(super) fn attest<T: HomebrewSpec + ?Sized>(
    verifier: &dyn AttestationVerifier,
    spec: &T,
    fetched: &[Fetched],
    source_ref: &str,
    commit: &str,
) -> Result<(), UpdateError> {
    for archive in fetched {
        verifier
            .verify(
                &archive.name,
                &archive.bytes,
                spec.source_repo(),
                spec.signer(),
                source_ref,
                commit,
            )
            .map_err(|failure| UpdateError::Attestation {
                archive: archive.name.clone(),
                failure,
            })?;
    }
    Ok(())
}

pub(super) fn inspect(
    formula: &FormulaConfig,
    fetched: &[Fetched],
    limits: &Limits,
) -> Result<(), UpdateError> {
    for archive in fetched {
        let binary = archive::check(&archive.bytes, &formula.bin, archive.target, limits).map_err(
            |failure| UpdateError::Archive {
                archive: archive.name.clone(),
                failure,
            },
        )?;
        let arch = match archive.target {
            ReleaseTarget::MacosArm64 => MachoArch::Arm64,
            ReleaseTarget::MacosX64 => MachoArch::X86_64,
            ReleaseTarget::LinuxX64 | ReleaseTarget::LinuxArm64 => {
                elf::check(&binary, archive.target).map_err(|failure| UpdateError::Elf {
                    archive: archive.name.clone(),
                    failure,
                })?;
                continue;
            }
        };
        check_macho(
            &binary,
            &Expectation {
                arch,
                max_minos: parse_minos(&formula.macos_deployment_target)?,
            },
        )
        .map_err(|failure| UpdateError::Macho {
            archive: archive.name.clone(),
            failure,
        })?;
    }
    Ok(())
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}
