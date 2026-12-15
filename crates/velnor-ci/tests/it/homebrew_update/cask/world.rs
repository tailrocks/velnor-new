// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::Write;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use sha2::{Digest, Sha256};
use velnor_ci::homebrew::{ApiAsset, ApiRelease, Limits, UpdateMode, UpdateReport, update_cask};
use velnor_release::homebrew::{Existing, Version, expand_asset_template};
use velnor_release::{CaskConfig, Channel, ReleaseTarget, TapRepo, parse_config};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use super::super::fakes::{FakeSource, FakeVerifier};
use super::super::world::{COMMIT, SUMS_ID, data, sha256_hex};
use crate::macho::bundle::{self, Entitlements};

pub(super) fn macho(target: ReleaseTarget) -> Vec<u8> {
    match target {
        ReleaseTarget::MacosArm64 => {
            bundle::bytes(INFO_PLIST, bundle::CODE_RESOURCES, Entitlements::None)
        }
        ReleaseTarget::MacosX64 => std::fs::read(data("macho/hello-x86_64-apple-darwin"))
            .unwrap_or_else(|e| unreachable!("{e}")),
        ReleaseTarget::LinuxArm64 | ReleaseTarget::LinuxX64 => unreachable!("macOS only"),
    }
}

pub(super) fn zip_custom(build: impl FnOnce(&mut ZipWriter<std::io::Cursor<Vec<u8>>>)) -> Vec<u8> {
    let mut writer = ZipWriter::new(std::io::Cursor::new(Vec::new()));
    build(&mut writer);
    writer
        .finish()
        .unwrap_or_else(|e| unreachable!("{e}"))
        .into_inner()
}

pub(super) fn zip_bundle(entries: &[(&str, &[u8], Option<u32>)]) -> Vec<u8> {
    let cursor = std::io::Cursor::new(Vec::new());
    let mut writer = ZipWriter::new(cursor);
    for (path, content, mode) in entries {
        let mut opts = SimpleFileOptions::default();
        if let Some(m) = mode {
            opts = opts.unix_permissions(*m);
        }
        writer
            .start_file(*path, opts)
            .unwrap_or_else(|e| unreachable!("{e}"));
        writer
            .write_all(content)
            .unwrap_or_else(|e| unreachable!("{e}"));
    }
    writer
        .finish()
        .unwrap_or_else(|e| unreachable!("{e}"))
        .into_inner()
}

pub(super) fn zip_with_symlink(
    entries: &[(&str, &[u8], Option<u32>)],
    link_path: &str,
    link_target: &str,
) -> Vec<u8> {
    let cursor = std::io::Cursor::new(Vec::new());
    let mut writer = ZipWriter::new(cursor);
    for (path, content, mode) in entries {
        let mut opts = SimpleFileOptions::default();
        if let Some(m) = mode {
            opts = opts.unix_permissions(*m);
        }
        writer
            .start_file(*path, opts)
            .unwrap_or_else(|e| unreachable!("{e}"));
        writer
            .write_all(content)
            .unwrap_or_else(|e| unreachable!("{e}"));
    }
    writer
        .add_symlink(link_path, link_target, SimpleFileOptions::default())
        .unwrap_or_else(|e| unreachable!("{e}"));
    writer
        .finish()
        .unwrap_or_else(|e| unreachable!("{e}"))
        .into_inner()
}

pub(super) const INFO_PLIST: &[u8] = b"<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n  <key>CFBundleExecutable</key>\n  <string>widget</string>\n</dict>\n</plist>\n";

pub(super) fn udif_mish(
    table_sectors: u64,
    data_offset: u64,
    chunks: &[(u32, u64, u64, u64)],
) -> Vec<u8> {
    let mut mish = vec![0_u8; 204 + chunks.len() * 40];
    mish[0..4].copy_from_slice(b"mish");
    mish[4..8].copy_from_slice(&1_u32.to_be_bytes());
    mish[16..24].copy_from_slice(&table_sectors.to_be_bytes());
    mish[24..32].copy_from_slice(&data_offset.to_be_bytes());
    let count = u32::try_from(chunks.len()).unwrap_or_else(|e| unreachable!("{e}"));
    mish[200..204].copy_from_slice(&count.to_be_bytes());
    for (idx, &(kind, sectors, comp_off, comp_len)) in chunks.iter().enumerate() {
        let base = 204 + idx * 40;
        mish[base..base + 4].copy_from_slice(&kind.to_be_bytes());
        mish[base + 16..base + 24].copy_from_slice(&sectors.to_be_bytes());
        mish[base + 24..base + 32].copy_from_slice(&comp_off.to_be_bytes());
        mish[base + 32..base + 40].copy_from_slice(&comp_len.to_be_bytes());
    }
    mish
}

pub(super) fn udif_plist(tables: &[&[u8]]) -> Vec<u8> {
    let mut xml = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\">\n<dict>\n  <key>resource-fork</key>\n  <dict>\n    <key>blkx</key>\n    <array>\n",
    );
    for mish in tables {
        let b64 = STANDARD.encode(mish);
        let _ = writeln!(xml, "      <dict><key>Data</key><data>{b64}</data></dict>");
    }
    xml.push_str("    </array>\n  </dict>\n</dict>\n</plist>\n");
    xml.into_bytes()
}

pub(super) fn udif_dmg(data_len: usize, xml: &[u8]) -> Vec<u8> {
    let mut out = vec![0_u8; data_len + xml.len() + 512];
    let xml_off = data_len;
    out[xml_off..xml_off + xml.len()].copy_from_slice(xml);
    let trailer = data_len + xml.len();
    out[trailer..trailer + 4].copy_from_slice(b"koly");
    out[trailer + 4..trailer + 8].copy_from_slice(&4_u32.to_be_bytes());
    out[trailer + 8..trailer + 12].copy_from_slice(&512_u32.to_be_bytes());
    out[trailer + 24..trailer + 32].copy_from_slice(&0_u64.to_be_bytes());
    out[trailer + 32..trailer + 40].copy_from_slice(&(data_len as u64).to_be_bytes());
    out[trailer + 216..trailer + 224].copy_from_slice(&(xml_off as u64).to_be_bytes());
    out[trailer + 224..trailer + 232].copy_from_slice(&(xml.len() as u64).to_be_bytes());
    out
}

pub(super) fn dmg_bytes(payload_len: usize) -> Vec<u8> {
    let data_len = payload_len.max(512);
    let sectors = (data_len as u64).div_ceil(512);
    let mish = udif_mish(sectors, 0, &[(1, sectors, 0, data_len as u64)]);
    let xml = udif_plist(&[&mish]);
    udif_dmg(data_len, &xml)
}

pub(super) fn code_resources_entry() -> (&'static str, &'static [u8], Option<u32>) {
    (
        "Widget.app/Contents/_CodeSignature/CodeResources",
        bundle::CODE_RESOURCES,
        Some(0o644),
    )
}

pub(super) fn valid_zip_for(app: &str, target: ReleaseTarget) -> Vec<u8> {
    let plist = format!("{app}/Contents/Info.plist");
    let resources = format!("{app}/Contents/_CodeSignature/CodeResources");
    let bin = format!("{app}/Contents/MacOS/widget");
    let macho_bytes = macho(target);
    let mut entries: Vec<(&str, &[u8], Option<u32>)> = vec![
        (&plist, INFO_PLIST, Some(0o644)),
        (&bin, macho_bytes.as_slice(), Some(0o755)),
    ];
    if target == ReleaseTarget::MacosArm64 {
        entries.insert(1, (&resources, bundle::CODE_RESOURCES, Some(0o644)));
    }
    zip_bundle(&entries)
}

pub(super) struct CaskWorld {
    pub(super) cask: CaskConfig,
    pub(super) tap: TapRepo,
    pub(super) tag: String,
    pub(super) commit: String,
    pub(super) release: ApiRelease,
    pub(super) bodies: BTreeMap<u64, Vec<u8>>,
    pub(super) files: BTreeMap<String, String>,
    pub(super) default_branch: String,
}

impl CaskWorld {
    pub(super) fn stable(toml: &str, tag: &str, version: &str, preview: bool) -> Self {
        let parsed_cfg = parse_config(toml).unwrap_or_else(|e| unreachable!("{e}"));
        let cask = parsed_cfg
            .casks
            .into_iter()
            .next()
            .unwrap_or_else(|| unreachable!("cask"));
        let mut bodies = BTreeMap::new();
        let mut assets = Vec::new();
        let mut sums = String::new();
        let ver_opt = (!preview).then(|| Version::parse(version).unwrap_or_else(|| unreachable!()));
        for (idx, (target, template)) in cask.assets.iter().enumerate() {
            let name = match &ver_opt {
                Some(v) => expand_asset_template(template, v),
                None => template.clone(),
            };
            let ext_is_dmg = std::path::Path::new(&name)
                .extension()
                .is_some_and(|e| e == "dmg");
            let data = if ext_is_dmg {
                dmg_bytes(1024 + idx)
            } else {
                valid_zip_for(cask.app.as_str(), *target)
            };
            let id = 20 + idx as u64;
            let _ = writeln!(sums, "{}  {name}", sha256_hex(&data));
            bodies.insert(id, data);
            assets.push(ApiAsset { id, name });
        }
        let mut extra_assets = vec![ApiAsset {
            id: SUMS_ID,
            name: "SHA256SUMS".to_owned(),
        }];
        bodies.insert(SUMS_ID, sums.into_bytes());
        if preview {
            bodies.insert(2, format!("{version}\n").into_bytes());
            bodies.insert(3, format!("{COMMIT}\n").into_bytes());
            extra_assets.push(ApiAsset {
                id: 2,
                name: "VERSION".to_owned(),
            });
            extra_assets.push(ApiAsset {
                id: 3,
                name: "COMMIT".to_owned(),
            });
        }
        assets.extend(extra_assets);
        let release_name = if preview { version } else { tag };
        let mut files = BTreeMap::new();
        files.insert(
            "Cargo.toml".to_owned(),
            "[package]\nname = \"widget\"\ndescription = \"Widget from manifest.\"\nhomepage = \"https://acme.example/manifest\"\n".to_owned(),
        );
        let is_preview = preview || cask.channel == Channel::Preview;
        Self {
            cask,
            tap: TapRepo::parse("tailrocks/homebrew-tap").unwrap_or_else(|| unreachable!()),
            tag: tag.to_owned(),
            commit: COMMIT.to_owned(),
            release: ApiRelease {
                tag_name: tag.to_owned(),
                name: Some(release_name.to_owned()),
                draft: false,
                prerelease: is_preview,
                assets,
            },
            bodies,
            files,
            default_branch: "main".to_owned(),
        }
    }

    pub(super) fn rebuild_sums(&mut self) {
        let mut sums = String::new();
        for asset in &self.release.assets {
            if asset.id >= 20 {
                let bytes = &self.bodies[&asset.id];
                let digest: String =
                    Sha256::digest(bytes)
                        .iter()
                        .fold(String::new(), |mut s, b| {
                            use std::fmt::Write;
                            let _ = write!(s, "{b:02x}");
                            s
                        });
                let _ = writeln!(sums, "{digest}  {}", asset.name);
            }
        }
        self.bodies.insert(SUMS_ID, sums.into_bytes());
    }

    pub(super) fn replace_zip(&mut self, asset_id: u64, bytes: Vec<u8>) {
        self.bodies.insert(asset_id, bytes);
        self.rebuild_sums();
    }

    pub(super) fn source(&self) -> FakeSource {
        FakeSource {
            releases: vec![self.release.clone()],
            default_branch: self.default_branch.clone(),
            assets: self.bodies.clone(),
            files: self.files.clone(),
            commits: vec![self.commit.clone()],
            answer_as: None,
            calls: RefCell::new(Vec::new()),
        }
    }

    pub(super) fn run(
        &self,
        mode: UpdateMode<'_>,
        existing: &Existing,
        verifier: &FakeVerifier,
        limits: &Limits,
    ) -> Result<UpdateReport, velnor_ci::homebrew::UpdateError> {
        update_cask(
            &self.cask,
            &self.tap,
            mode,
            existing,
            &self.source(),
            verifier,
            limits,
        )
    }
}
