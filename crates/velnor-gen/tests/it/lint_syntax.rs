// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt::Write as _;

use velnor_gen::expected_files;

use crate::facts::{TestResult, path};

fn lock_entry(name: &str, version: &str) -> Result<String, std::fmt::Error> {
    let mut text = format!(
        "[[tools.\"{name}\"]]\nversion = \"{version}\"\nspecifiers = [\"{version}\"]\n\n"
    );
    for platform in ["linux-arm64", "linux-x64", "macos-arm64", "macos-x64"] {
        write!(
            text,
            "[tools.\"{name}\".\"platforms.{platform}\"]\nchecksum = \"sha256:0000000000000000000000000000000000000000000000000000000000000000\"\nurl = \"https://example.invalid/{name}\"\n\n"
        )?;
    }
    Ok(text)
}

fn check_sample(sample: &str, expected: &[(&str, &[&str])]) -> TestResult {
    let mut view = crate::golden::load(&crate::golden::samples().join(sample))?;
    let config_path = path(".velnor/rust-ci.toml")?;
    let mut config = view
        .files
        .get(&config_path)
        .map(|bytes| String::from_utf8(bytes.clone()))
        .transpose()?
        .unwrap_or_default();
    if !config.is_empty() && !config.ends_with('\n') {
        config.push('\n');
    }
    config.push_str("[[lint]]\nkind = 'arbitre'\nconfig = '.github/arbitre.yaml'\n");
    view.files.insert(config_path.clone(), config.into_bytes());
    view.tracked_paths.insert(config_path);
    let mise_path = path("mise.toml")?;
    let mise = view
        .files
        .get(&mise_path)
        .map(|bytes| String::from_utf8(bytes.clone()))
        .transpose()?
        .unwrap_or_else(|| "[tools]\n".to_owned());
    let mise = mise.replace(
        "[tools]\n",
        "[tools]\n\"github:jdx/arbitre\" = \"v3.1.0\"\nnode = \"24.0.0\"\n",
    );
    view.files.insert(mise_path.clone(), mise.into_bytes());
    view.tracked_paths.insert(mise_path);
    let lock_path = path("mise.lock")?;
    let mut lock = view
        .files
        .get(&lock_path)
        .map(|bytes| String::from_utf8(bytes.clone()))
        .transpose()?
        .unwrap_or_default();
    if !lock.is_empty() && !lock.ends_with('\n') {
        lock.push('\n');
    }
    lock.push_str(&lock_entry("github:jdx/arbitre", "v3.1.0")?);
    lock.push_str(&lock_entry("node", "24.0.0")?);
    view.files.insert(lock_path.clone(), lock.into_bytes());
    view.tracked_paths.insert(lock_path);
    let lock_path = path(".velnor/rust-ci.lock")?;
    let lock = String::from_utf8(view.files.get(&lock_path).ok_or("no helper lock")?.clone())?;
    let rest = lock.split_once('\n').ok_or("empty helper lock")?.1;
    view.files.insert(
        lock_path,
        format!("version = \"0.1.143\"\n{rest}").into_bytes(),
    );
    let files = expected_files(&view)?;
    for (file, text) in &files {
        assert!(
            !text.contains("# jactionlint ignore="),
            "{sample} {file} still has jactionlint ignores"
        );
    }
    for (workflow, rules) in expected {
        let file = path(&format!(".github/workflows/{workflow}"))?;
        let text = files
            .get(&file)
            .ok_or_else(|| format!("{sample} {file} missing"))?;
        for rule in *rules {
            let marker = format!("# arbitre ignore={rule}");
            assert!(
                text.contains(&marker),
                "{sample} {workflow} lacks {marker}"
            );
        }
    }
    Ok(())
}

#[test]
fn arbitre_syntax_reaches_every_rendered_workflow() -> TestResult {
    check_sample(
        "full-run-off",
        &[("ci.yml", &["shellcheck", "unused-job-output"])],
    )?;
    check_sample(
        "release-two-roots",
        &[
            ("release.yml", &["dangerous-triggers"]),
            ("ci.yml", &["shellcheck", "unused-job-output"]),
        ],
    )?;
    check_sample(
        "release-bin-tap-cask",
        &[
            ("preview.yml", &["concurrency-cancels-release"]),
            ("ci.yml", &["shellcheck", "unused-job-output"]),
        ],
    )?;
    check_sample(
        "image-private-handoff",
        &[("image.yml", &["shellcheck"]), ("ci.yml", &["shellcheck"])],
    )?;
    check_sample(
        "homebrew-tap",
        &[("update-formula.yml", &[]), ("formula-check.yml", &[])],
    )?;
    check_sample(
        "declared-workflows",
        &[("release-checks.yml", &[]), ("ci.yml", &[])],
    )?;
    Ok(())
}
