// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fmt::Write;
use std::path::PathBuf;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use sha2::{Digest, Sha256};
use velnor_ci::homebrew::{
    ApiAsset, ApiRelease, Limits, Outcome, UpdateError, UpdateMode, UpdateReport, update_formula,
};
use velnor_release::homebrew::{Existing, Version};
use velnor_release::{FormulaConfig, ReleaseTarget, TapRepo, parse_config};

use super::fakes::{FakeSource, FakeVerifier};
use crate::image_candidate::fixture::{gzip, member_mode, tar_members};

pub(crate) const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";
pub(crate) const SUMS_ID: u64 = 1;

pub(crate) fn data(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/it/data")
        .join(name)
}

pub(crate) fn recorded_json(name: &str) -> String {
    std::fs::read_to_string(data("homebrew").join(name))
        .unwrap_or_else(|e| unreachable!("recorded {name}: {e}"))
}

pub(crate) fn recorded_text(name: &str) -> String {
    let value: serde_json::Value = serde_json::from_str(&recorded_json(name))
        .unwrap_or_else(|e| unreachable!("recorded {name}: {e}"));
    let wrapped = value["content"]
        .as_str()
        .unwrap_or_default()
        .replace('\n', "");
    let bytes = STANDARD
        .decode(wrapped)
        .unwrap_or_else(|e| unreachable!("recorded {name}: {e}"));
    String::from_utf8(bytes).unwrap_or_else(|e| unreachable!("recorded {name}: {e}"))
}

pub(crate) fn formula_text(name: &str) -> String {
    std::fs::read_to_string(data("homebrew/Formula").join(format!("{name}.rb")))
        .unwrap_or_else(|e| unreachable!("expected {name}: {e}"))
}

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .fold(String::new(), |mut text, byte| {
            let _ = write!(text, "{byte:02x}");
            text
        })
}

pub(crate) const TASKROCK_IDENTITY: &str = "name = \"taskrock\"\nsource = \"tailrocks/taskrock\"\nsigner = \".github/workflows/release.yml\"\ntag = \"v{{ version }}\"\nmanifest = \"crates/taskrock/Cargo.toml\"\ndepends_on = [\"gh\"]\n\n[formula.test]\nargs = [\"template\", \"Bug\"]\nexpect = \"## What happens\"\n";

pub(crate) fn document(identity: &str, platforms: &str) -> String {
    format!(
        "schema = 1\nbot_app = \"acme-tap-bot\"\n\n[[formula]]\n{identity}\n[formula.platforms]\n{platforms}"
    )
}

pub(crate) fn config(identity: &str, platforms: &str) -> FormulaConfig {
    parse_config(&document(identity, platforms))
        .unwrap_or_else(|e| unreachable!("{e}"))
        .formulas
        .into_iter()
        .next()
        .unwrap_or_else(|| unreachable!("one formula"))
}

pub(crate) fn platforms(name: &str) -> String {
    format!(
        "macos-arm64 = \"{name}-aarch64-apple-darwin.tar.gz\"\nmacos-x64 = \"{name}-x86_64-apple-darwin.tar.gz\"\nlinux-arm64 = \"{name}-aarch64-unknown-linux-musl.tar.gz\"\nlinux-x64 = \"{name}-x86_64-unknown-linux-musl.tar.gz\"\n"
    )
}

pub(crate) fn elf(machine: u16) -> Vec<u8> {
    let mut bytes = vec![0_u8; 64];
    bytes[..7].copy_from_slice(&[0x7f, b'E', b'L', b'F', 2, 1, 1]);
    bytes[18..20].copy_from_slice(&machine.to_le_bytes());
    bytes
}

fn binary(target: ReleaseTarget) -> Vec<u8> {
    let file = match target {
        ReleaseTarget::MacosArm64 => "hello-aarch64-apple-darwin",
        ReleaseTarget::MacosX64 => "hello-x86_64-apple-darwin",
        ReleaseTarget::LinuxArm64 => return elf(0xb7),
        ReleaseTarget::LinuxX64 => return elf(0x3e),
    };
    std::fs::read(data("macho").join(file)).unwrap_or_else(|e| unreachable!("{file}: {e}"))
}

pub(crate) fn archive_of(bin: &str, content: &[u8], mode: u32) -> Vec<u8> {
    gzip(&tar_members(vec![member_mode(bin, content, b'0', mode)]))
}

pub(crate) const RENDER_ORDER: [ReleaseTarget; 4] = [
    ReleaseTarget::MacosArm64,
    ReleaseTarget::MacosX64,
    ReleaseTarget::LinuxArm64,
    ReleaseTarget::LinuxX64,
];

#[derive(Clone)]
pub(crate) struct World {
    pub(crate) formula: FormulaConfig,
    pub(crate) tap: TapRepo,
    pub(crate) tag: String,
    pub(crate) release: ApiRelease,
    pub(crate) bodies: BTreeMap<u64, Vec<u8>>,
    pub(crate) files: BTreeMap<String, String>,
    pub(crate) archives: Vec<(ReleaseTarget, String, u64)>,
    pub(crate) commits: Vec<String>,
}

pub(crate) fn tap() -> TapRepo {
    TapRepo::parse("tailrocks/homebrew-tap").unwrap_or_else(|| unreachable!("a tap"))
}

impl World {
    pub(crate) fn new(formula: FormulaConfig, tag: &str, version: &str) -> Self {
        let parsed = Version::parse(version).unwrap_or_else(|| unreachable!("a version"));
        let mut bodies = BTreeMap::new();
        let mut archives = Vec::new();
        for (index, target) in RENDER_ORDER.into_iter().enumerate() {
            let Some(template) = formula.assets.get(&target) else {
                continue;
            };
            let name = velnor_release::homebrew::expand_asset_template(template, &parsed);
            let id = 10 + index as u64;
            bodies.insert(id, archive_of(&formula.bin, &binary(target), 0o755));
            archives.push((target, name, id));
        }
        let mut world = Self {
            formula,
            tap: tap(),
            tag: tag.to_owned(),
            release: ApiRelease {
                tag_name: tag.to_owned(),
                name: Some(tag.to_owned()),
                draft: false,
                prerelease: false,
                assets: Vec::new(),
            },
            bodies,
            files: BTreeMap::new(),
            archives,
            commits: vec![COMMIT.to_owned()],
        };
        world.publish();
        world
    }

    pub(crate) fn taskrock() -> Self {
        let formula = config(TASKROCK_IDENTITY, &platforms("taskrock"));
        let mut world = Self::new(formula, "v0.4.1", "0.4.1");
        world.files.insert(
            "crates/taskrock/Cargo.toml".to_owned(),
            recorded_text("contents-crate-Cargo.toml.json"),
        );
        world.files.insert(
            "Cargo.toml".to_owned(),
            recorded_text("contents-workspace-Cargo.toml.json"),
        );
        world
    }

    pub(crate) fn velnor_gen() -> Self {
        let formula = config(
            "name = \"velnor-gen\"\nsource = \"tailrocks/velnor-new\"\nsigner = \".github/workflows/release.yml\"\ntag = \"tools-v{{ version }}\"\nmanifest = \"crates/velnor-gen/Cargo.toml\"\ndepends_on = [\"zstd\", \"gh\"]\n",
            &platforms("velnor-gen"),
        );
        let mut world = Self::new(formula, "tools-v0.1.118", "0.1.118");
        world.files.insert(
            "crates/velnor-gen/Cargo.toml".to_owned(),
            "[package]\nname = \"velnor-gen\"\ndescription = \"Generate the CI workflows of a Rust repository.\"\nhomepage = \"https://github.com/tailrocks/velnor-new\"\nlicense = \"Apache-2.0 OR MIT\"\n".to_owned(),
        );
        world
    }

    pub(crate) fn publish(&mut self) {
        let mut sums = String::new();
        let mut assets = vec![ApiAsset {
            id: SUMS_ID,
            name: "SHA256SUMS".to_owned(),
        }];
        for (_, name, id) in &self.archives {
            let _ = writeln!(sums, "{}  {name}", sha256_hex(&self.bodies[id]));
            assets.push(ApiAsset {
                id: *id,
                name: name.clone(),
            });
        }
        let _ = writeln!(sums, "{}  unrelated.txt", "e".repeat(64));
        self.bodies.insert(SUMS_ID, sums.into_bytes());
        self.release.assets = assets;
    }

    pub(crate) fn name_of(&self, target: ReleaseTarget) -> String {
        self.archives
            .iter()
            .find(|(candidate, _, _)| *candidate == target)
            .map_or_else(String::new, |(_, name, _)| name.clone())
    }

    pub(crate) fn id_of(&self, target: ReleaseTarget) -> u64 {
        self.archives
            .iter()
            .find(|(candidate, _, _)| *candidate == target)
            .map_or(0, |(_, _, id)| *id)
    }

    pub(crate) fn source(&self) -> FakeSource {
        FakeSource {
            releases: vec![self.release.clone()],
            default_branch: "main".to_owned(),
            assets: self.bodies.clone(),
            files: self.files.clone(),
            commits: self.commits.clone(),
            answer_as: None,
            calls: RefCell::new(Vec::new()),
        }
    }

    pub(crate) fn expected(&self, name: &str) -> String {
        let mut text = formula_text(name);
        for (target, placeholder) in RENDER_ORDER.into_iter().zip(["a", "b", "c", "d"]) {
            let actual = sha256_hex(&self.bodies[&self.id_of(target)]);
            text = text.replace(&placeholder.repeat(64), &actual);
        }
        text
    }

    pub(crate) fn run(
        &self,
        mode: UpdateMode<'_>,
        existing: &Existing,
        source: &FakeSource,
        verifier: &FakeVerifier,
    ) -> Result<UpdateReport, UpdateError> {
        self.run_with(mode, existing, source, verifier, &Limits::RELEASE)
    }

    pub(crate) fn run_with(
        &self,
        mode: UpdateMode<'_>,
        existing: &Existing,
        source: &FakeSource,
        verifier: &FakeVerifier,
        limits: &Limits,
    ) -> Result<UpdateReport, UpdateError> {
        update_formula(
            &self.formula,
            &self.tap,
            mode,
            existing,
            source,
            verifier,
            limits,
        )
    }

    pub(crate) fn updated_text(&self) -> String {
        let report = self
            .run(
                UpdateMode::Dispatch(&self.tag),
                &Existing::Absent,
                &self.source(),
                &FakeVerifier::default(),
            )
            .unwrap_or_else(|e| unreachable!("{e}"));
        match report.outcome {
            Outcome::Updated(updated) => updated.text,
            other => unreachable!("{other:?}"),
        }
    }
}
