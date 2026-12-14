// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt::Write as _;

use velnor_release::{FormulaName, ReleaseError, ReleaseFiles};

use crate::fixture::{files, refusal};

pub(super) const HEADER: &str =
    "family_tag = \"tools-v{{ version }}\"\nfamily_trigger = \"tag_push\"\nattest = true\n";
pub(super) const APP_TAP: &str =
    "[[binaries]]\npackage = \"app\"\n[tap]\nrepo = \"acme/homebrew-tools\"\n";

fn plz(packages: &[&str]) -> String {
    let mut text = "[workspace]\ngit_tag_name = \"{{ package }}-v{{ version }}\"\ngit_release_draft = true\nrelease_always = false\nsemver_check = false\npublish_no_verify = true\npublish_timeout = \"5m\"\ngit_only = true\n".to_owned();
    for package in packages {
        let _ = writeln!(text, "\n[[package]]\nname = \"{package}\"\nrelease = false");
    }
    text
}

pub(super) fn tap_files(packages: &[&str], toml: &str) -> ReleaseFiles {
    let mut input = files();
    input.release_plz_toml.insert(".".to_owned(), plz(packages));
    input.release_toml = Some(toml.to_owned());
    input
}

pub(super) fn app_refusal(tap_section: &str) -> Option<ReleaseError> {
    refusal(&tap_files(
        &["app"],
        &format!("{HEADER}[[binaries]]\npackage = \"app\"\n{tap_section}"),
    ))
}

pub(super) fn tap_refusal(extra_tap_lines: &str) -> Option<ReleaseError> {
    app_refusal(&format!(
        "[tap]\nrepo = \"acme/homebrew-tools\"\n{extra_tap_lines}"
    ))
}

pub(super) fn binaries(packages: &[&str]) -> String {
    packages.iter().fold(String::new(), |mut out, package| {
        let _ = writeln!(out, "[[binaries]]\npackage = \"{package}\"");
        out
    })
}

pub(super) fn names(items: &[&str]) -> Result<Vec<FormulaName>, Box<dyn std::error::Error>> {
    items
        .iter()
        .map(|item| Ok(FormulaName::parse(item)?))
        .collect()
}
