// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::io::{Cursor, Read};

use velnor_release::{AppBundle, CaskConfig, ReleaseTarget};
use zip::read::ZipFile;
use zip::{ZipArchive, ZipReadOptions};

use super::UpdateError;
use super::archive::{ArchiveError, Limits, Paths};
pub use super::dmg::check_dmg;
use super::plist::{MAX_PLIST_BYTES, PlistValue, parse_xml_plist, valid_bundle_executable};
use super::verify::Fetched;
use crate::macho::{
    AppSignature, Expectation, MachoArch, MachoError, check as check_macho, check_app,
    parse_dot_minos, parse_minos,
};

const MAX_CASK_ZIP_MEMBERS: usize = 10_000;
const OWNER_EXECUTE: u32 = 0o100;
const S_IFMT: u32 = 0o17_0000;
const S_IFDIR: u32 = 0o04_0000;
const S_IFREG: u32 = 0o10_0000;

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
        limit: u64,
        too_large: ArchiveError,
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
            if (out.len() + n) as u64 > limit {
                return Err(too_large);
            }
            out.extend_from_slice(&chunk[..n]);
        }
        Ok(out)
    }
}

fn validate_entry_path(raw_bytes: &[u8], name: &str, is_dir: bool) -> Result<String, ArchiveError> {
    if !raw_bytes
        .iter()
        .all(|b| (0x20..=0x7E).contains(b) && *b != b'\\')
    {
        return Err(ArchiveError::UnsafePath);
    }
    let Ok(raw_str) = std::str::from_utf8(raw_bytes) else {
        return Err(ArchiveError::UnsafePath);
    };
    if name != raw_str
        || raw_str.is_empty()
        || raw_str.starts_with('/')
        || (!is_dir && raw_str.ends_with('/'))
    {
        return Err(ArchiveError::UnsafePath);
    }
    let normalized = if is_dir {
        raw_str.trim_end_matches('/')
    } else {
        raw_str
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

struct ZipBinary {
    path: String,
    data: Vec<u8>,
    executable: bool,
}

struct ZipScanState<'a> {
    info_path: String,
    resources_path: String,
    macos_prefix: String,
    limits: &'a Limits,
    paths: Paths,
    budget: Budget,
    info_plist: Option<Vec<u8>>,
    code_resources: Option<Vec<u8>>,
    binaries: Vec<ZipBinary>,
}

impl ZipScanState<'_> {
    fn visit(&mut self, entry: &mut ZipFile<'_, Cursor<&[u8]>>) -> Result<(), ArchiveError> {
        let is_dir = entry.is_dir();
        if entry.is_symlink() {
            return Err(ArchiveError::UnsupportedMember);
        }
        if let Some(mode) = entry.unix_mode() {
            let kind = mode & S_IFMT;
            let allowed = if is_dir {
                kind == 0 || kind == S_IFDIR
            } else {
                kind == 0 || kind == S_IFREG
            };
            if !allowed {
                return Err(ArchiveError::UnsupportedMember);
            }
        }
        if is_dir && (entry.size() != 0 || entry.compressed_size() != 0) {
            return Err(ArchiveError::Malformed);
        }
        let raw_name = entry.name_raw().to_vec();
        let entry_name = entry.name().map_err(|_| ArchiveError::UnsafePath)?;
        let path = validate_entry_path(&raw_name, &entry_name, is_dir)?;
        if is_dir {
            self.paths.directory(&path)?;
            return Ok(());
        }
        self.paths.file(&path)?;
        if entry.size() > self.budget.remaining {
            return Err(ArchiveError::ExpandedTooLarge);
        }
        if path.starts_with(&self.macos_prefix) {
            if entry.size() > self.limits.binary {
                return Err(ArchiveError::BinaryTooLarge);
            }
            let executable = entry
                .unix_mode()
                .is_some_and(|mode| mode & OWNER_EXECUTE != 0);
            let data =
                self.budget
                    .read_capped(entry, self.limits.binary, ArchiveError::BinaryTooLarge)?;
            if data.is_empty() {
                return Err(ArchiveError::Malformed);
            }
            self.binaries.push(ZipBinary {
                path,
                data,
                executable,
            });
        } else if path == self.info_path {
            let data =
                self.budget
                    .read_capped(entry, MAX_PLIST_BYTES as u64, ArchiveError::Malformed)?;
            if data.is_empty() {
                return Err(ArchiveError::MissingInfoPlist);
            }
            self.info_plist = Some(data);
        } else if path == self.resources_path {
            let data = self.budget.read_capped(
                entry,
                self.limits.expanded,
                ArchiveError::ExpandedTooLarge,
            )?;
            self.code_resources = Some(data);
        } else {
            drain_entry(entry, &mut self.budget)?;
        }
        Ok(())
    }
}

fn validate_plist_and_executable(
    info_bytes: &[u8],
    app: &AppBundle,
    info_path: &str,
    max_minos: crate::macho::Minos,
    binaries: &[ZipBinary],
) -> Result<String, UpdateError> {
    let wrap = |failure: ArchiveError| UpdateError::Archive {
        archive: app.to_string(),
        failure,
    };
    let plist = parse_xml_plist(info_bytes).map_err(|_| wrap(ArchiveError::Malformed))?;
    let exe = match plist.get("CFBundleExecutable") {
        Some(PlistValue::String(name)) if valid_bundle_executable(name) => name.as_str(),
        _ => return Err(wrap(ArchiveError::Malformed)),
    };
    if let Some(min_val) = plist.get("LSMinimumSystemVersion") {
        let PlistValue::String(version_text) = min_val else {
            return Err(wrap(ArchiveError::Malformed));
        };
        let ls_minos =
            parse_dot_minos(version_text).ok_or_else(|| wrap(ArchiveError::Malformed))?;
        if ls_minos > max_minos {
            return Err(UpdateError::Macho {
                archive: info_path.to_owned(),
                failure: MachoError::TooNew {
                    found: ls_minos,
                    max: max_minos,
                },
            });
        }
    }
    let expected_exec = format!("{app}/Contents/MacOS/{exe}");
    let Some(entry) = binaries.iter().find(|entry| entry.path == expected_exec) else {
        return Err(wrap(ArchiveError::MissingBinary));
    };
    if !entry.executable {
        return Err(wrap(ArchiveError::NotExecutable));
    }
    Ok(expected_exec)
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
    if archive.has_duplicate_names() {
        return Err(wrap(ArchiveError::Duplicate));
    }
    if archive.offset() != 0 {
        return Err(wrap(ArchiveError::Malformed));
    }
    archive
        .validate_header_consistency()
        .map_err(|_| wrap(ArchiveError::Malformed))?;
    if archive.len() > MAX_CASK_ZIP_MEMBERS {
        return Err(wrap(ArchiveError::Malformed));
    }
    let mut scan = ZipScanState {
        info_path: format!("{app}/Contents/Info.plist"),
        resources_path: format!("{app}/Contents/_CodeSignature/CodeResources"),
        macos_prefix: format!("{app}/Contents/MacOS/"),
        limits,
        paths: Paths::new(true),
        budget: Budget {
            remaining: limits.expanded,
        },
        info_plist: None,
        code_resources: None,
        binaries: Vec::new(),
    };
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index_with_options(
                index,
                ZipReadOptions::new().enforce_header_consistency(true),
            )
            .map_err(|_| wrap(ArchiveError::Malformed))?;
        scan.visit(&mut entry).map_err(wrap)?;
    }
    let info_bytes = scan
        .info_plist
        .ok_or_else(|| wrap(ArchiveError::MissingInfoPlist))?;
    let main_path = validate_plist_and_executable(
        &info_bytes,
        app,
        &scan.info_path,
        max_minos,
        &scan.binaries,
    )?;
    let arch = match target {
        ReleaseTarget::MacosArm64 => MachoArch::Arm64,
        ReleaseTarget::MacosX64 => MachoArch::X86_64,
        ReleaseTarget::LinuxArm64 | ReleaseTarget::LinuxX64 => {
            return Err(wrap(ArchiveError::UnsupportedMember));
        }
    };
    let signature = AppSignature {
        info_plist: &info_bytes,
        code_resources: scan.code_resources.as_deref(),
    };
    let expect = Expectation { arch, max_minos };
    for entry in scan.binaries {
        if entry.path == main_path {
            check_app(&entry.data, expect, &signature)
        } else {
            check_macho(&entry.data, &expect)
        }
        .map_err(|failure| UpdateError::Macho {
            archive: entry.path,
            failure,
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
