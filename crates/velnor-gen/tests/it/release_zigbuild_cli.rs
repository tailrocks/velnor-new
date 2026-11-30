// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::release_fixture::{APP, release_view};
use crate::release_symlink::{Scratch, copy_tree, git};
use std::error::Error;
use std::fs;
use std::path::Path;
use std::process::{Command, Output};
use velnor_model::RepoPath;

type TestResult = Result<(), Box<dyn Error>>;
const DIAGNOSTIC: &str = "release: mise.toml and mise.lock must pin `zig` on `ubuntu-24.04-arm` for the zigbuild compile of the release binaries";
const DISABLED: &str =
    "mise.toml: release builds with cargo zigbuild require mise lockfiles to be enabled";

fn checkout(name: &str) -> Result<Scratch, Box<dyn Error>> {
    let path = std::env::temp_dir().join(format!("velnor-zigbuild-{name}-{}", std::process::id()));
    fs::remove_dir_all(&path).ok();
    let scratch = Scratch(path);
    let sample =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../generator/samples/release-bin/view");
    copy_tree(&sample, &scratch.0)?;
    fs::remove_file(scratch.0.join(".github/workflows/ci.yml"))?;
    let view = release_view(&[APP], Some("[[binaries]]\npackage = \"app\"\n"))?;
    for name in ["mise.toml", "mise.lock"] {
        fs::write(
            scratch.0.join(name),
            view.files
                .get(&RepoPath::new(name)?)
                .ok_or("missing mise fixture")?,
        )?;
    }
    fs::create_dir_all(scratch.0.join("src"))?;
    fs::write(
        scratch.0.join("Cargo.toml"),
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    )?;
    fs::write(scratch.0.join("src/main.rs"), "fn main() {}\n")?;
    fs::write(
        scratch.0.join("Cargo.lock"),
        "version = 4\n\n[[package]]\nname = \"app\"\nversion = \"0.1.0\"\n",
    )?;
    git(&scratch.0, &["init", "--quiet"])?;
    git(&scratch.0, &["add", "--all"])?;
    Ok(scratch)
}

fn generate(path: &Path) -> Result<Output, Box<dyn Error>> {
    let cargo = velnor_test_support::real_cargo();
    let search = std::env::join_paths([
        cargo.parent().ok_or("no cargo parent")?,
        Path::new("/usr/bin"),
        Path::new("/bin"),
    ])?;
    Ok(Command::new(env!("CARGO_BIN_EXE_velnor-gen"))
        .args(["--root", ".", "generate"])
        .current_dir(path)
        .env("PATH", search)
        .env("MISE_TRUSTED_CONFIG_PATHS", path)
        .output()?)
}

fn refused(path: &Path, diagnostic: &str) -> TestResult {
    let output = generate(path)?;
    let stderr = String::from_utf8(output.stderr)?;
    assert_eq!(output.status.code(), Some(2), "{stderr}");
    assert!(
        stderr
            .lines()
            .any(|line| line == format!("velnor-gen: {diagnostic}")),
        "{stderr}"
    );
    assert!(!path.join(".github/workflows/release.yml").exists());
    Ok(())
}

fn succeeds(path: &Path) -> TestResult {
    let output = generate(path)?;
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let yaml = fs::read_to_string(path.join(".github/workflows/release.yml"))?;
    let workflow = crate::yaml_tree::parse(&yaml)?;
    let steps = workflow
        .at(&["jobs", "build-app-linux-arm64", "steps"])
        .ok_or("missing ARM64 build steps")?;
    assert!(steps.items().iter().any(|step| {
        step.get("run")
            .and_then(crate::yaml_tree::Node::text)
            .is_some_and(|run| run.starts_with("cargo zigbuild "))
    }));
    fs::remove_file(path.join(".github/workflows/release.yml"))?;
    Ok(())
}

fn alter_arm(lock: &str, mode: &str) -> Result<String, Box<dyn Error>> {
    let start = lock
        .find("[tools.zig.\"platforms.linux-arm64\"]\n")
        .ok_or("no zig ARM row")?;
    let end = start + lock[start..].find("\n\n").ok_or("no row end")?;
    let row = &lock[start..end];
    let changed = row
        .lines()
        .filter_map(|line| {
            if (mode == "url" && line.starts_with("url = "))
                || (mode == "missing" && line.starts_with("checksum = "))
            {
                None
            } else if line.starts_with("checksum = ") && mode == "malformed" {
                Some("checksum = \"invalid\"")
            } else {
                Some(line)
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    let changed = if mode == "additional" || mode == "additional-valid" {
        let checksum = if mode == "additional-valid" {
            ", checksum = \"sha256:3e35e8f6913af92558ba09d7155f74e35dd1f0024ef3cd891637433ae4eacbdd\""
        } else {
            ""
        };
        format!("{changed}\nadditional_artifacts = [{{ url = \"https://example.invalid/extra\"{checksum} }}]")
    } else {
        changed
    };
    Ok(format!("{}{changed}{}", &lock[..start], &lock[end..]))
}

#[test]
fn missing_arm_url_is_refused_then_restored() -> TestResult {
    let repo = checkout("url")?;
    let path = repo.0.join("mise.lock");
    let lock = fs::read_to_string(&path)?;
    fs::write(&path, alter_arm(&lock, "url")?)?;
    refused(&repo.0, DIAGNOSTIC)?;
    fs::write(path, lock)?;
    succeeds(&repo.0)
}

#[test]
fn invalid_arm_checksums_are_refused_then_restored() -> TestResult {
    let repo = checkout("checksum")?;
    let path = repo.0.join("mise.lock");
    let lock = fs::read_to_string(&path)?;
    for mode in ["missing", "malformed", "additional"] {
        fs::write(&path, alter_arm(&lock, mode)?)?;
        refused(&repo.0, DIAGNOSTIC)?;
        if mode == "additional" {
            fs::write(&path, alter_arm(&lock, "additional-valid")?)?;
        } else {
            fs::write(&path, &lock)?;
        }
        succeeds(&repo.0)?;
    }
    Ok(())
}

#[test]
fn disabled_lockfile_is_refused_then_restored() -> TestResult {
    let repo = checkout("disabled")?;
    let path = repo.0.join("mise.toml");
    let config = fs::read_to_string(&path)?;
    fs::write(&path, format!("{config}\n[settings]\nlockfile = false\n"))?;
    refused(&repo.0, DISABLED)?;
    fs::write(path, config)?;
    succeeds(&repo.0)
}
