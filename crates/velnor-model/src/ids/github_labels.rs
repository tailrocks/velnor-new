// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::release_runners::LEGACY_HOSTED_LABELS;

const GITHUB_HOSTED: &[&str] = &[
    "ubuntu-26.04",
    "ubuntu-26.04-arm",
    "ubuntu-slim",
    "macos-latest",
    "macos-latest-large",
    "macos-26",
    "macos-26-xlarge",
    "macos-26-intel",
    "macos-26-large",
    "macos-15",
    "macos-15-xlarge",
    "macos-15-intel",
    "macos-15-large",
    "macos-14",
    "windows-latest",
    "windows-2025",
    "windows-2025-vs2026",
    "windows-2022",
    "windows-11-arm",
    "windows-11-vs2026-arm",
];

#[must_use]
pub fn looks_github_hosted(label: &str) -> bool {
    let label = label.to_ascii_lowercase();
    GITHUB_HOSTED.contains(&label.as_str()) || LEGACY_HOSTED_LABELS.contains(&label.as_str())
}

#[must_use]
pub fn names_known_github_runner(label: &str) -> bool {
    let lower = label.to_ascii_lowercase();
    let sized = lower
        .strip_suffix("-large")
        .or_else(|| lower.strip_suffix("-xlarge"));
    let version = |text: &str| text == "latest" || text.bytes().all(|byte| byte.is_ascii_digit());
    let larger_macos = sized
        .and_then(|name| name.strip_prefix("macos-"))
        .is_some_and(version);
    let xcode = sized
        .unwrap_or(&lower)
        .strip_prefix("xcode-")
        .is_some_and(version);
    larger_macos
        || xcode
        || looks_github_hosted(label)
        || core_count_base(&lower).is_some_and(looks_github_hosted)
}

fn core_count_base(lower: &str) -> Option<&str> {
    let rest = lower
        .strip_suffix("-cores")
        .or_else(|| lower.strip_suffix("core"))?;
    let (base, count) = rest.rsplit_once('-')?;
    (!count.is_empty() && count.bytes().all(|byte| byte.is_ascii_digit())).then_some(base)
}
