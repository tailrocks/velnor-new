// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};

use sha2::{Digest, Sha256};
use velnor_release::homebrew::{Version, expand_asset_template, looks_like_date_version};
use velnor_release::{FormulaConfig, ReleaseTarget, TagForm};

use super::archive::{self, Limits};
use super::elf;
use super::{ApiRelease, AttestationVerifier, TapSource, UpdateError};
use crate::macho::{Expectation, MachoArch, check as check_macho, parse_minos};
use crate::publish::read_sums;
use crate::release::PlainName;

pub(super) const SUMS: &str = "SHA256SUMS";
const SUFFIX: &str = ".tar.gz";

pub(super) type Names = Vec<(ReleaseTarget, String)>;

pub(super) struct Located {
    pub(super) sums: u64,
    pub(super) archives: Vec<(ReleaseTarget, String, u64)>,
}

pub(super) enum Lookup {
    Found(Located),
    Missing(String),
}

pub(super) struct Fetched {
    pub(super) target: ReleaseTarget,
    pub(super) name: String,
    pub(super) bytes: Vec<u8>,
    pub(super) sha256: String,
}

pub(super) fn expand(formula: &FormulaConfig, version: &Version) -> Result<Names, UpdateError> {
    let name = formula.name.to_string();
    let mut seen = BTreeSet::new();
    let mut names = Names::new();
    for (target, template) in &formula.assets {
        let expanded = expand_asset_template(template, version);
        if PlainName::new("file", &expanded).is_err() || !expanded.ends_with(SUFFIX) {
            return Err(UpdateError::InvalidAssetName {
                formula: name,
                asset: expanded,
            });
        }
        if !seen.insert(expanded.clone()) {
            return Err(UpdateError::DuplicateExpandedAsset {
                formula: name,
                asset: expanded,
            });
        }
        let reads_version = matches!(formula.tag, TagForm::V | TagForm::Bare);
        if reads_version && looks_like_date_version(&expanded) {
            return Err(UpdateError::DateVersionAsset {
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

pub(super) fn locate(release: &ApiRelease, names: &Names) -> Result<Lookup, UpdateError> {
    let mut ids: BTreeMap<&str, u64> = BTreeMap::new();
    for asset in &release.assets {
        if ids.insert(asset.name.as_str(), asset.id).is_some() {
            return Err(UpdateError::DuplicateReleaseAsset {
                asset: asset.name.clone(),
            });
        }
    }
    let Some(sums) = ids.get(SUMS).copied() else {
        return Ok(Lookup::Missing(SUMS.to_owned()));
    };
    let mut archives = Vec::with_capacity(names.len());
    for (target, name) in names {
        let Some(id) = ids.get(name.as_str()).copied() else {
            return Ok(Lookup::Missing(name.clone()));
        };
        archives.push((*target, name.clone(), id));
    }
    Ok(Lookup::Found(Located { sums, archives }))
}

pub(super) fn fetch(
    source: &dyn TapSource,
    formula: &FormulaConfig,
    located: &Located,
    limits: &Limits,
) -> Result<Vec<Fetched>, UpdateError> {
    let sums_bytes = source.asset(&formula.source, located.sums, limits.sums)?;
    let sums = read_sums(&sums_bytes).map_err(UpdateError::InvalidSums)?;
    for (_, name, _) in &located.archives {
        if !sums.contains_key(name) {
            return Err(UpdateError::MissingSumsRow {
                archive: name.clone(),
            });
        }
    }
    let mut fetched = Vec::with_capacity(located.archives.len());
    for (target, name, id) in &located.archives {
        let bytes = source.asset(&formula.source, *id, limits.download)?;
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

pub(super) fn attest(
    verifier: &dyn AttestationVerifier,
    formula: &FormulaConfig,
    fetched: &[Fetched],
    commit: &str,
) -> Result<(), UpdateError> {
    for archive in fetched {
        verifier
            .verify(
                &archive.name,
                &archive.bytes,
                &formula.source,
                &formula.signer,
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
