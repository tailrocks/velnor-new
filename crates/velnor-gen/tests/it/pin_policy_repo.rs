// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use crate::pin_policy::policy_tool;

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

fn read(path: &str) -> Result<String, Box<dyn Error>> {
    Ok(std::fs::read_to_string(format!("{ROOT}/{path}"))?)
}

fn mismatch(place: &str, actual: &str, expected: &str) -> Option<String> {
    (actual != expected).then(|| format!("{place} pins {actual} but the policy pins {expected}"))
}

fn release_toolchains(text: &str) -> Vec<(&'static str, &str)> {
    let mut found = Vec::new();
    for line in text.lines().map(str::trim) {
        if let Some(value) = line.strip_prefix("RUSTUP_TOOLCHAIN:") {
            let value = value.trim().trim_matches('\'');
            if value != "stable" {
                found.push(("RUSTUP_TOOLCHAIN", value));
            }
        } else if let Some(rest) = line.strip_prefix("run: rustup toolchain install ") {
            found.extend(rest.split_whitespace().next().map(|v| ("rustup toolchain install", v)));
        }
        for part in line.split("rust[").skip(1) {
            let version = part.split_once("]@").map(|(_, tail)| tail);
            found.extend(version.and_then(|v| v.split('\'').next()).map(|v| ("mise exec rust", v)));
        }
    }
    found
}


fn lock_versions(lock: &toml::Table, tool: &str) -> Result<Vec<String>, Box<dyn Error>> {
    let entries = lock
        .get("tools")
        .and_then(toml::Value::as_table)
        .and_then(|tools| tools.get(tool))
        .and_then(toml::Value::as_array)
        .ok_or_else(|| format!(".velnor/mise.lock has no {tool} entry"))?;
    entries
        .iter()
        .map(|entry| {
            entry
                .get("version")
                .and_then(toml::Value::as_str)
                .map(str::to_owned)
                .ok_or_else(|| format!(".velnor/mise.lock {tool} entry has no version").into())
        })
        .collect()
}

fn rust_image_versions(text: &str) -> Vec<&str> {
    text.split(['"', ' ', '\n'])
        .filter_map(|word| word.strip_prefix("rust:"))
        .filter_map(|tag| tag.split(['@', '-']).next())
        .collect()
}

#[test]
fn repository_pins_match_the_version_policy() -> Result<(), Box<dyn Error>> {
    let rust = policy_tool("rust")?;
    let mbx = policy_tool("mr-boxington")?;
    let mut problems = Vec::new();

    let release = read(".github/workflows/release.yml")?;
    let toolchains = release_toolchains(&release);
    assert!(toolchains.len() >= 3, "release.yml pins the toolchain {} times", toolchains.len());
    for (what, version) in toolchains {
        problems.extend(mismatch(&format!("release.yml {what}"), version, &rust));
    }

    let lock: toml::Table = read(".velnor/mise.lock")?.parse()?;
    for (tool, expected) in [("rust", &rust), ("mr-boxington", &mbx)] {
        let versions = lock_versions(&lock, tool)?;
        if versions.len() != 1 {
            problems.push(format!(".velnor/mise.lock has {} {tool} entries", versions.len()));
        }
        for version in versions {
            problems.extend(mismatch(&format!(".velnor/mise.lock {tool}"), &version, expected));
        }
    }

    let mise: toml::Table = read(".velnor/mise.toml")?.parse()?;
    let requested = mise
        .get("tools")
        .and_then(|tools| tools.get("mr-boxington"))
        .and_then(toml::Value::as_str)
        .ok_or(".velnor/mise.toml pins no mr-boxington")?;
    problems.extend(mismatch(".velnor/mise.toml mr-boxington", requested.trim_start_matches('v'), &mbx));

    for file in ["local/docker/velnor-local/Dockerfile", "crates/velnor-local/src/images.rs"] {
        let text = read(file)?;
        let images = rust_image_versions(&text);
        assert!(!images.is_empty(), "{file} pins no rust: image");
        for version in images {
            problems.extend(mismatch(&format!("{file} rust: tag"), version, &rust));
        }
    }

    assert!(
        problems.is_empty(),
        "repository pins disagree with .velnor/version-policy.toml:\n{}",
        problems.join("\n")
    );
    Ok(())
}
