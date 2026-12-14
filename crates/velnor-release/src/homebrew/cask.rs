// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt::Write;

use super::error_cask::CaskProblem;
use super::formula::{description, release_header, too_large};
use super::{
    CaskConfig, CaskMetadata, HomebrewError, HomebrewKind, MAX_FORMULA_BYTES, PREVIEW_TAG_PREFIX,
    ReleaseFacts, TagForm, ruby_string,
};
use crate::{MacosVersion, ReleaseTarget, TapRepo};

pub fn render_cask(
    cask: &CaskConfig,
    tap: &TapRepo,
    release: &ReleaseFacts,
    metadata: &CaskMetadata,
) -> Result<String, HomebrewError> {
    let name = cask.name.as_str();
    let mut out = release_header(&cask.source, tap, HomebrewKind::Cask, name, release)?;
    let _ = writeln!(out, "cask {} do", ruby_string(name)?);
    let url_tag = tag_expression(&cask.tag, release)?;
    let arm = release.archives.get(&ReleaseTarget::MacosArm64);
    let intel = release.archives.get(&ReleaseTarget::MacosX64);
    match (arm, intel) {
        (Some(arm), Some(intel)) => {
            let _ = writeln!(
                out,
                "  arch arm: {}, intel: {}\n",
                ruby_string(&arm.name)?,
                ruby_string(&intel.name)?
            );
            let _ = writeln!(
                out,
                "  version {}",
                ruby_string(&release.version.to_string())?
            );
            let _ = writeln!(
                out,
                "  sha256 arm:   {},\n         intel: {}\n",
                ruby_string(&arm.sha256)?,
                ruby_string(&intel.sha256)?
            );
            let _ = writeln!(
                out,
                "  url \"https://github.com/{}/releases/download/{url_tag}/#{{arch}}\"",
                cask.source
            );
        }
        (Some(archive), None) | (None, Some(archive)) => {
            write_single_arch(&mut out, cask, &url_tag, archive, release)?;
        }
        (None, None) => {
            let platform = cask
                .assets
                .keys()
                .next()
                .map_or("macos-arm64", |target| target.file_suffix())
                .to_owned();
            return Err(HomebrewError::cask(
                name,
                CaskProblem::MissingArchive { platform },
            ));
        }
    }
    let _ = writeln!(out, "  name {}", ruby_string(&cask.display_name)?);
    let desc = description(name, &metadata.description)?;
    let _ = writeln!(out, "  desc {}", ruby_string(&desc)?);
    let homepage = normalize_homepage(&metadata.homepage);
    let _ = writeln!(out, "  homepage {}", ruby_string(&homepage)?);
    out.push('\n');
    for peer in &cask.conflicts_with {
        let _ = writeln!(
            out,
            "  conflicts_with cask: {}",
            ruby_string(&tap.install_name(peer.as_str()))?
        );
    }
    match (arm, intel) {
        (Some(_), None) => out.push_str("  depends_on arch: :arm64\n"),
        (None, Some(_)) => out.push_str("  depends_on arch: :x86_64\n"),
        _ => {}
    }
    out.push_str(&depends_on_macos(&cask.macos_deployment_target));
    let _ = writeln!(out, "\n  app {}", ruby_string(cask.app.as_str())?);
    if let Some(caveats) = &cask.caveats {
        write_caveats(&mut out, caveats)?;
    }
    out.push_str("end\n");
    if out.len() > MAX_FORMULA_BYTES {
        return Err(too_large(HomebrewKind::Cask, name));
    }
    Ok(out)
}

fn normalize_homepage(url: &str) -> String {
    let Some((prefix_len, rest)) = url
        .strip_prefix("https://")
        .map(|rest| (8, rest))
        .or_else(|| url.strip_prefix("http://").map(|rest| (7, rest)))
    else {
        return url.to_owned();
    };
    if rest.is_empty() {
        return url.to_owned();
    }
    match rest.find(['/', '?', '#']) {
        None => format!("{url}/"),
        Some(0) => url.to_owned(),
        Some(pos) if rest.as_bytes()[pos] == b'/' => url.to_owned(),
        Some(pos) => format!("{}/{}", &url[..prefix_len + pos], &rest[pos..]),
    }
}

fn write_single_arch(
    out: &mut String,
    cask: &CaskConfig,
    url_tag: &str,
    archive: &super::Archive,
    release: &ReleaseFacts,
) -> Result<(), HomebrewError> {
    let _ = writeln!(
        out,
        "  version {}",
        ruby_string(&release.version.to_string())?
    );
    let _ = writeln!(out, "  sha256 {}\n", ruby_string(&archive.sha256)?);
    let asset = ruby_string(&archive.name)?;
    let inner = asset
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .unwrap_or(&archive.name);
    let _ = writeln!(
        out,
        "  url \"https://github.com/{}/releases/download/{url_tag}/{inner}\"",
        cask.source
    );
    Ok(())
}

fn tag_expression(tag_form: &TagForm, release: &ReleaseFacts) -> Result<String, HomebrewError> {
    match tag_form {
        TagForm::V => Ok("v#{version}".to_owned()),
        TagForm::Bare => Ok("#{version}".to_owned()),
        TagForm::Prefixed { prefix } => Ok(format!("{prefix}v#{{version}}")),
        TagForm::Preview => {
            if release.commit.chars().any(char::is_control) {
                return Err(HomebrewError::ControlCharacter);
            }
            let tail = release
                .commit
                .get(7..)
                .filter(|rest| {
                    rest.len() == 33
                        && rest
                            .bytes()
                            .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
                })
                .ok_or_else(|| HomebrewError::NoConsistentVersion {
                    kind: HomebrewKind::Cask,
                    formula: release.tag.clone(),
                    source: release.commit.clone(),
                })?;
            Ok(format!("{PREVIEW_TAG_PREFIX}#{{version[-7..]}}{tail}"))
        }
    }
}

fn depends_on_macos(target: &str) -> String {
    let major = MacosVersion::parse(target).map_or(11, |version| version.major);
    let symbol = match major {
        12 => ":monterey",
        13 => ":ventura",
        14 => ":sonoma",
        15 => ":sequoia",
        26 => ":tahoe",
        27 => ":golden_gate",
        _ => return "  depends_on :macos\n".to_owned(),
    };
    format!("  depends_on macos: {symbol}\n")
}

fn write_caveats(out: &mut String, text: &str) -> Result<(), HomebrewError> {
    let trimmed = text.trim_end_matches('\n');
    if trimmed.chars().any(|ch| ch.is_control() && ch != '\n') {
        return Err(HomebrewError::ControlCharacter);
    }
    out.push('\n');
    if !trimmed.contains('\n') {
        let _ = writeln!(out, "  caveats {}", ruby_string(trimmed)?);
        return Ok(());
    }
    if trimmed
        .lines()
        .any(|line| matches!(line.trim(), "EOS" | "'EOS'"))
    {
        return Err(HomebrewError::ControlCharacter);
    }
    out.push_str("  caveats <<~EOS\n");
    for line in trimmed.split('\n') {
        if line.is_empty() {
            out.push('\n');
        } else {
            out.push_str("    ");
            push_ruby_body(out, line);
            out.push('\n');
        }
    }
    out.push_str("  EOS\n");
    Ok(())
}

fn push_ruby_body(out: &mut String, text: &str) {
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '#' if matches!(chars.peek(), Some('{' | '@' | '$')) => out.push_str("\\#"),
            other => out.push(other),
        }
    }
}
