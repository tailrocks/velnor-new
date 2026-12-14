// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use velnor_release::homebrew::{
    Archive, CrateMetadata, FormulaVersion, ReleaseFacts, ReleaseIdentity, Version,
    parse_release_urls, render_formula,
};
use velnor_release::{
    FormulaConfig, HomebrewError, HomebrewKind, PreviewVersion, ReleaseTarget, TagForm, TapRepo,
    parse_config,
};

use crate::fixture::TestResult;

mod decide;
mod identity;
mod preview;
mod render;

fn formula_text(name: &str) -> String {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../velnor-ci/tests/it/data/homebrew/Formula/"
    );
    std::fs::read_to_string(format!("{path}{name}.rb"))
        .unwrap_or_else(|e| unreachable!("expected formula {name}: {e}"))
}

pub(super) fn taskrock_expected() -> String {
    formula_text("taskrock")
}

pub(super) fn velnor_gen_expected() -> String {
    formula_text("velnor-gen")
}

const PLATFORMS: &str = "[formula.platforms]\nmacos-arm64 = \"{name}-aarch64-apple-darwin.tar.gz\"\nmacos-x64 = \"{name}-x86_64-apple-darwin.tar.gz\"\nlinux-arm64 = \"{name}-aarch64-unknown-linux-musl.tar.gz\"\nlinux-x64 = \"{name}-x86_64-unknown-linux-musl.tar.gz\"\n";

pub(super) fn version(text: &str) -> Version {
    Version::parse(text).unwrap_or_else(|| unreachable!("a version"))
}

pub(super) fn preview_version(text: &str) -> PreviewVersion {
    PreviewVersion::parse(text).unwrap_or_else(|e| unreachable!("a preview version: {e}"))
}

pub(super) fn identity(tag: &str, text: &str) -> ReleaseIdentity {
    ReleaseIdentity {
        tag: tag.to_owned(),
        version: FormulaVersion::Stable(version(text)),
    }
}

pub(super) fn preview_identity(tag: &str, text: &str) -> ReleaseIdentity {
    ReleaseIdentity {
        tag: tag.to_owned(),
        version: FormulaVersion::Preview(preview_version(text)),
    }
}

pub(super) fn no_version(formula: &FormulaConfig) -> HomebrewError {
    HomebrewError::NoConsistentVersion {
        kind: HomebrewKind::Formula,
        formula: formula.name.to_string(),
        source: formula.source.to_string(),
    }
}

pub(super) fn tap() -> TapRepo {
    TapRepo::parse("tailrocks/homebrew-tap").unwrap_or_else(|| unreachable!("a valid tap"))
}

pub(super) fn config(identity: &str, platforms: &str) -> FormulaConfig {
    let text =
        format!("schema = 1\nbot_app = \"acme-tap-bot\"\n\n[[formula]]\n{identity}\n{platforms}");
    let parsed = parse_config(&text).unwrap_or_else(|e| unreachable!("{e}"));
    parsed
        .formulas
        .into_iter()
        .next()
        .unwrap_or_else(|| unreachable!("one formula"))
}

pub(super) fn taskrock() -> FormulaConfig {
    config(
        "name = \"taskrock\"\nsource = \"tailrocks/taskrock\"\nsigner = \".github/workflows/release.yml\"\ntag = \"v{{ version }}\"\ndepends_on = [\"gh\"]\n\n[formula.test]\nargs = [\"template\", \"Bug\"]\nexpect = \"## What happens\"\n",
        &PLATFORMS.replace("{name}", "taskrock"),
    )
}

pub(super) fn velnor_gen() -> FormulaConfig {
    config(
        "name = \"velnor-gen\"\nsource = \"tailrocks/velnor-new\"\nsigner = \".github/workflows/release.yml\"\ntag = \"tools-v{{ version }}\"\ndepends_on = [\"zstd\", \"gh\"]\n",
        &PLATFORMS.replace("{name}", "velnor-gen"),
    )
}

pub(super) fn digest(target: ReleaseTarget) -> String {
    let letter = match target {
        ReleaseTarget::MacosArm64 => "a",
        ReleaseTarget::MacosX64 => "b",
        ReleaseTarget::LinuxArm64 => "c",
        ReleaseTarget::LinuxX64 => "d",
    };
    letter.repeat(64)
}

pub(super) fn facts(formula: &FormulaConfig, tag: &str, version: &str) -> ReleaseFacts {
    let parsed = Version::parse(version).unwrap_or_else(|| unreachable!("a version"));
    let archives: BTreeMap<_, _> = formula
        .assets
        .iter()
        .map(|(target, template)| {
            (
                *target,
                Archive {
                    name: template.replace("{{ version }}", version),
                    sha256: digest(*target),
                },
            )
        })
        .collect();
    ReleaseFacts {
        tag: tag.to_owned(),
        commit: "0123456789abcdef0123456789abcdef01234567".to_owned(),
        version: FormulaVersion::Stable(parsed),
        archives,
    }
}

pub(super) fn taskrock_metadata() -> CrateMetadata {
    CrateMetadata {
        description: "Plan and run agent work on GitHub Issues and Projects.".to_owned(),
        homepage: "https://github.com/tailrocks/taskrock".to_owned(),
        license: "Apache-2.0".to_owned(),
    }
}

pub(super) fn velnor_gen_metadata() -> CrateMetadata {
    CrateMetadata {
        description: "Generate the CI workflows of a Rust repository".to_owned(),
        homepage: "https://github.com/tailrocks/velnor-new".to_owned(),
        license: "Apache-2.0 OR MIT".to_owned(),
    }
}

pub(super) fn render_taskrock(metadata: &CrateMetadata) -> Result<String, HomebrewError> {
    let formula = taskrock();
    render_formula(
        &formula,
        &tap(),
        &facts(&formula, "v0.4.1", "0.4.1"),
        metadata,
    )
}

#[test]
fn both_documented_formulas_render_byte_for_byte() -> TestResult {
    let taskrock = taskrock();
    let rendered = render_formula(
        &taskrock,
        &tap(),
        &facts(&taskrock, "v0.4.1", "0.4.1"),
        &taskrock_metadata(),
    )?;
    assert_eq!(rendered, taskrock_expected());
    let velnor_gen = velnor_gen();
    let rendered = render_formula(
        &velnor_gen,
        &tap(),
        &facts(&velnor_gen, "tools-v0.1.118", "0.1.118"),
        &velnor_gen_metadata(),
    )?;
    assert_eq!(rendered, velnor_gen_expected());
    Ok(())
}

#[test]
fn url_version_accepts_only_supported_stable_tags() {
    let forms = [
        (
            "bare",
            config(
                "name = \"widget\"\nsource = \"acme/widget\"\nsigner = \".github/workflows/release.yml\"\ntag = \"{{ version }}\"\n",
                "[formula.platforms]\nlinux-x64 = \"widget-x86_64-unknown-linux-musl.tar.gz\"\n",
            ),
        ),
        (
            "v",
            config(
                "name = \"widget\"\nsource = \"acme/widget\"\nsigner = \".github/workflows/release.yml\"\ntag = \"v{{ version }}\"\n",
                "[formula.platforms]\nlinux-x64 = \"widget-x86_64-unknown-linux-musl.tar.gz\"\n",
            ),
        ),
        (
            "prefixed",
            config(
                "name = \"widget\"\nsource = \"acme/widget\"\nsigner = \".github/workflows/release.yml\"\ntag = \"tools-v{{ version }}\"\n",
                "[formula.platforms]\nlinux-x64 = \"widget-x86_64-unknown-linux-musl.tar.gz\"\n",
            ),
        ),
    ];
    let url = |formula: &FormulaConfig, tag: &str| {
        let hint = match formula.tag {
            TagForm::Prefixed { .. } => ", tag: \"1.2.3\"",
            _ => "",
        };
        format!(
            "  url \"https://github.com/acme/widget/releases/download/{tag}/widget-x86_64-unknown-linux-musl.tar.gz\"{hint}\n"
        )
    };
    let accepted = [
        ("bare", "1.2.3"),
        ("v", "v1.2.3"),
        ("prefixed", "tools-v1.2.3"),
    ];
    let refused = [
        "tools-1.2.3",
        "tools-0.1.116-rc.1",
        "v1.2.3-rc.1",
        "1.2.3-rc.1",
        "preview-0123456789abcdef0123456789abcdef01234567",
        "v1.2",
        "release-v1.2.3",
    ];
    for (name, formula) in &forms {
        let msg = no_version(formula).to_string();
        assert!(msg.contains("formula ") && !msg.contains("cask "), "{msg}");
        for (form, tag) in accepted {
            let outcome = parse_release_urls(&url(formula, tag), formula);
            if form == *name {
                assert_eq!(outcome, Ok(identity(tag, "1.2.3")), "{name} {tag}");
            } else {
                assert_eq!(outcome, Err(no_version(formula)), "{name} {tag}");
            }
        }
        for tag in refused {
            assert_eq!(
                parse_release_urls(&url(formula, tag), formula),
                Err(no_version(formula)),
                "{name} {tag}"
            );
        }
    }
}
