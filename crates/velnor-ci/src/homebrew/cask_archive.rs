// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::io::{Cursor, Read};

use velnor_release::{AppBundle, CaskConfig, ReleaseTarget};
use zip::ZipArchive;
use zip::read::ZipFile;

use super::UpdateError;
use super::archive::{ArchiveError, Limits};
use super::verify::Fetched;
use crate::macho::{Expectation, MachoArch, check as check_macho, parse_minos};

const DMG_TRAILER_LEN: usize = 512;
const DMG_MAGIC: &[u8; 4] = b"koly";
const S_IFMT: u32 = 0o17_0000;
const S_IFLNK: u32 = 0o12_0000;

struct Budget {
    remaining: u64,
}

impl Budget {
    fn consume(&mut self, amount: u64) -> Result<(), ArchiveError> {
        if amount > self.remaining {
            return Err(ArchiveError::ExpandedTooLarge);
        }
        self.remaining -= amount;
        Ok(())
    }

    fn read_capped(
        &mut self,
        reader: &mut impl Read,
        binary_limit: Option<u64>,
    ) -> Result<Vec<u8>, ArchiveError> {
        let mut out = Vec::new();
        let mut chunk = [0_u8; 8192];
        loop {
            let n = reader
                .read(&mut chunk)
                .map_err(|_| ArchiveError::Malformed)?;
            if n == 0 {
                break;
            }
            self.consume(n as u64)?;
            if let Some(limit) = binary_limit
                && (out.len() + n) as u64 > limit
            {
                return Err(ArchiveError::BinaryTooLarge);
            }
            if binary_limit.is_some() {
                out.extend_from_slice(&chunk[..n]);
            } else if out.is_empty() {
                out.push(chunk[0]);
            }
        }
        Ok(out)
    }
}

fn validate_entry_path(raw: &str, is_dir: bool) -> Result<String, ArchiveError> {
    if raw.is_empty()
        || raw.starts_with('/')
        || raw.contains('\\')
        || raw.chars().any(char::is_control)
        || (!is_dir && raw.ends_with('/'))
    {
        return Err(ArchiveError::UnsafePath);
    }
    let normalized = if is_dir {
        raw.trim_end_matches('/')
    } else {
        raw
    };
    if normalized.is_empty()
        || normalized
            .split('/')
            .any(|part| matches!(part, "" | "." | ".."))
    {
        return Err(ArchiveError::UnsafePath);
    }
    Ok(normalized.to_owned())
}

pub fn check_dmg(bytes: &[u8], limits: &Limits) -> Result<(), ArchiveError> {
    if bytes.len() as u64 > limits.download {
        return Err(ArchiveError::DownloadTooLarge);
    }
    if bytes.len() < DMG_TRAILER_LEN {
        return Err(ArchiveError::InvalidDmg);
    }
    let trailer_start = bytes.len() - DMG_TRAILER_LEN;
    if &bytes[trailer_start..trailer_start + 4] != DMG_MAGIC {
        return Err(ArchiveError::InvalidDmg);
    }
    Ok(())
}

struct ZipScanState<'a> {
    info_path: String,
    macos_prefix: String,
    limits: &'a Limits,
    seen_exact: BTreeSet<String>,
    seen_folded: BTreeSet<String>,
    budget: Budget,
    saw_info_plist: bool,
    binaries: Vec<(String, Vec<u8>)>,
}

impl ZipScanState<'_> {
    fn visit(&mut self, entry: &mut ZipFile<'_, Cursor<&[u8]>>) -> Result<(), ArchiveError> {
        let is_dir = entry.is_dir();
        if entry.is_symlink()
            || entry
                .unix_mode()
                .is_some_and(|mode| mode & S_IFMT == S_IFLNK)
        {
            return Err(ArchiveError::UnsupportedMember);
        }
        let raw_name = entry.name().map_err(|_| ArchiveError::UnsafePath)?;
        let path = validate_entry_path(&raw_name, is_dir)?;
        if !self.seen_exact.insert(path.clone()) {
            return Err(ArchiveError::Duplicate);
        }
        if !self.seen_folded.insert(path.to_ascii_lowercase()) {
            return Err(ArchiveError::Collision);
        }
        if is_dir {
            return Ok(());
        }
        if entry.size() > self.budget.remaining {
            return Err(ArchiveError::ExpandedTooLarge);
        }
        if path.starts_with(&self.macos_prefix) {
            if entry.size() > self.limits.binary {
                return Err(ArchiveError::BinaryTooLarge);
            }
            let data = self.budget.read_capped(entry, Some(self.limits.binary))?;
            if data.is_empty() {
                return Err(ArchiveError::Malformed);
            }
            self.binaries.push((path, data));
        } else if path == self.info_path {
            let sample = self.budget.read_capped(entry, None)?;
            if sample.is_empty() {
                return Err(ArchiveError::MissingInfoPlist);
            }
            self.saw_info_plist = true;
        } else {
            drain_entry(entry, &mut self.budget)?;
        }
        Ok(())
    }
}

pub fn check_zip(
    bytes: &[u8],
    app: &AppBundle,
    target: ReleaseTarget,
    max_minos: crate::macho::Minos,
    limits: &Limits,
) -> Result<(), UpdateError> {
    let wrap = |failure: ArchiveError| UpdateError::Archive {
        archive: app.to_string(),
        failure,
    };
    if bytes.len() as u64 > limits.download {
        return Err(wrap(ArchiveError::DownloadTooLarge));
    }
    let mut archive =
        ZipArchive::new(Cursor::new(bytes)).map_err(|_| wrap(ArchiveError::Malformed))?;
    let mut scan = ZipScanState {
        info_path: format!("{app}/Contents/Info.plist"),
        macos_prefix: format!("{app}/Contents/MacOS/"),
        limits,
        seen_exact: BTreeSet::new(),
        seen_folded: BTreeSet::new(),
        budget: Budget {
            remaining: limits.expanded,
        },
        saw_info_plist: false,
        binaries: Vec::new(),
    };
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|_| wrap(ArchiveError::Malformed))?;
        scan.visit(&mut entry).map_err(wrap)?;
    }
    if !scan.saw_info_plist {
        return Err(wrap(ArchiveError::MissingInfoPlist));
    }
    if scan.binaries.is_empty() {
        return Err(wrap(ArchiveError::MissingBinary));
    }
    let arch = match target {
        ReleaseTarget::MacosArm64 => MachoArch::Arm64,
        ReleaseTarget::MacosX64 => MachoArch::X86_64,
        ReleaseTarget::LinuxArm64 | ReleaseTarget::LinuxX64 => {
            return Err(wrap(ArchiveError::UnsupportedMember));
        }
    };
    for (entry_name, data) in scan.binaries {
        check_macho(&data, &Expectation { arch, max_minos }).map_err(|failure| {
            UpdateError::Macho {
                archive: entry_name,
                failure,
            }
        })?;
    }
    Ok(())
}

fn drain_entry(reader: &mut impl Read, budget: &mut Budget) -> Result<(), ArchiveError> {
    let mut buf = [0_u8; 8192];
    loop {
        let n = reader.read(&mut buf).map_err(|_| ArchiveError::Malformed)?;
        if n == 0 {
            return Ok(());
        }
        budget.consume(n as u64)?;
    }
}

pub(super) fn inspect_cask(
    cask: &CaskConfig,
    fetched: &[Fetched],
    limits: &Limits,
) -> Result<(), UpdateError> {
    let max_minos = parse_minos(&cask.macos_deployment_target)?;
    for archive in fetched {
        let ext = std::path::Path::new(&archive.name).extension();
        if ext.is_some_and(|ext| ext == "dmg") {
            check_dmg(&archive.bytes, limits).map_err(|failure| UpdateError::Archive {
                archive: archive.name.clone(),
                failure,
            })?;
        } else if ext.is_some_and(|ext| ext == "zip") {
            check_zip(&archive.bytes, &cask.app, archive.target, max_minos, limits).map_err(
                |error| match error {
                    UpdateError::Archive { failure, .. } => UpdateError::Archive {
                        archive: archive.name.clone(),
                        failure,
                    },
                    UpdateError::Macho { failure, .. } => UpdateError::Macho {
                        archive: archive.name.clone(),
                        failure,
                    },
                    other => other,
                },
            )?;
        } else {
            return Err(UpdateError::Archive {
                archive: archive.name.clone(),
                failure: ArchiveError::Malformed,
            });
        }
    }
    Ok(())
}
