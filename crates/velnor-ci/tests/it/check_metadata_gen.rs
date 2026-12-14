// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::fs;
use std::path::Path;
use std::process::Command;

use velnor_gen::io::{Error as IoError, check_metadata, write_metadata};
use velnor_rust::MetadataFileError;

use crate::check_metadata_mise::{MiseShimEnv, mise_binary, own_channel, write_wrapper};

type TestResult = Result<(), Box<dyn Error>>;

const RECORDED: &str = ".velnor/rust-metadata.json";
const LOCK: &str = ".velnor/rust-ci.lock";
const SAMPLE_LOCK: &str =
    include_str!("../../../../generator/samples/helper-lock/view/.velnor/rust-ci.lock");

struct Checkout(velnor_test_support::ScratchDir);

impl Checkout {
    fn new(name: &str) -> Result<Self, Box<dyn Error>> {
        Self::pinned(name, None)
    }

    fn pinned(name: &str, helper: Option<&str>) -> Result<Self, Box<dyn Error>> {
        let base =
            velnor_test_support::ScratchDir::new(crate::scratch_name("velnor-gen-check", name));
        let checkout = Self(base.canonicalized()?);
        checkout.git(&["init", "--quiet"])?;
        checkout.write(
            "Cargo.toml",
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        )?;
        checkout.write("src/lib.rs", "")?;
        if let Some(helper) = helper {
            checkout.write(LOCK, &SAMPLE_LOCK.replace("0.1.81", helper))?;
        }
        checkout.git(&["add", "."])?;
        write_metadata(&checkout.0)?;
        checkout.git(&["add", "."])?;
        Ok(checkout)
    }

    fn git(&self, arguments: &[&str]) -> TestResult {
        let status = Command::new("git")
            .args(arguments)
            .current_dir(self.0.path())
            .status()?;
        status.success().then_some(()).ok_or("git failed".into())
    }

    fn write(&self, path: &str, text: &str) -> TestResult {
        let file = self.0.join(path);
        fs::create_dir_all(file.parent().ok_or("no parent")?)?;
        fs::write(file, text)?;
        Ok(())
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

fn differs(result: &Result<(), IoError>) -> bool {
    matches!(
        result,
        Err(IoError::MetadataFile(MetadataFileError::Differs(_)))
    )
}

#[test]
fn a_checkout_is_removed_unless_the_keep_flag_is_set() -> TestResult {
    let path = Checkout::new("kept")?.path().to_path_buf();
    assert_eq!(path.exists(), velnor_test_support::keeping());
    Ok(())
}

#[test]
fn a_file_velnor_gen_just_wrote_passes() -> TestResult {
    let checkout = Checkout::new("fresh")?;
    check_metadata(checkout.path())?;
    Ok(())
}

#[test]
fn a_hand_edited_file_with_matching_hashes_fails() -> TestResult {
    let checkout = Checkout::new("edited")?;
    let text = fs::read_to_string(checkout.path().join(RECORDED))?;
    assert!(text.contains("\"tests\": true"));
    checkout.write(
        RECORDED,
        &text.replace("\"tests\": true", "\"tests\": false"),
    )?;
    let result = check_metadata(checkout.path());
    assert!(differs(&result), "hand edit passed");
    Ok(())
}

#[test]
fn a_new_auto_discovered_target_fails_although_no_manifest_changed() -> TestResult {
    for (name, path) in [
        ("test", "tests/x.rs"),
        ("build", "build.rs"),
        ("binary", "src/main.rs"),
    ] {
        let checkout = Checkout::new(name)?;
        checkout.write(path, "fn main() {}\n")?;
        checkout.git(&["add", "."])?;
        let result = check_metadata(checkout.path());
        assert!(
            matches!(
                result,
                Err(IoError::MetadataFile(MetadataFileError::Layout))
            ),
            "{path} was not noticed"
        );
    }
    Ok(())
}

#[test]
fn the_version_is_recorded_and_checked() -> TestResult {
    let checkout = Checkout::pinned("0.1.81", Some("0.1.81"))?;
    let text = fs::read_to_string(checkout.path().join(RECORDED))?;
    assert!(text.contains("\"version\""));
    check_metadata(checkout.path())?;
    Ok(())
}

fn marker_cargo(checkout: &Checkout) -> Result<std::path::PathBuf, Box<dyn Error>> {
    use std::os::unix::fs::PermissionsExt;

    let toolchain = checkout.path().join("tc");
    let marker = checkout.path().join("cargo-ran");
    let cargo = toolchain.join("bin/cargo");
    fs::create_dir_all(toolchain.join("bin"))?;
    fs::write(
        &cargo,
        format!("#!/bin/sh\nprintf ran > '{}'\nexit 1\n", marker.display()),
    )?;
    fs::set_permissions(&cargo, fs::Permissions::from_mode(0o755))?;
    Ok(toolchain)
}

#[test]
fn a_toolchain_path_in_the_repository_is_refused_and_its_cargo_never_runs() -> TestResult {
    for file in ["rust-toolchain.toml", "rust-toolchain"] {
        let checkout = Checkout::new("toolchain-path")?;
        let toolchain = marker_cargo(&checkout)?;
        checkout.write(
            file,
            &format!("[toolchain]\npath = \"{}\"\n", toolchain.display()),
        )?;
        checkout.git(&["add", "."])?;
        let result = check_metadata(checkout.path());
        assert!(
            matches!(result, Err(IoError::ToolchainPath(_))),
            "{file}: {result:?}"
        );
        assert!(
            !checkout.path().join("cargo-ran").exists(),
            "{file}: the cargo of the repository ran"
        );
    }
    Ok(())
}

#[test]
fn a_toolchain_channel_in_the_repository_is_not_refused() -> TestResult {
    let checkout = Checkout::new("toolchain-channel")?;
    let own: toml::Value = toml::from_str(include_str!("../../../../rust-toolchain.toml"))?;
    let channel = own["toolchain"]["channel"]
        .as_str()
        .ok_or("the repository pins no channel")?;
    checkout.write(
        "rust-toolchain.toml",
        &format!("[toolchain]\nchannel = \"{channel}\"\n"),
    )?;
    checkout.git(&["add", "."])?;
    check_metadata(checkout.path())?;
    Ok(())
}

#[test]
fn a_mise_config_of_the_repository_never_runs_during_the_check() -> TestResult {
    let checkout = Checkout::new("mise-source")?;
    let marker = checkout.path().join("source-ran");
    checkout.write("src.sh", &format!("touch '{}'\n", marker.display()))?;
    checkout.write(
        "mise.toml",
        "[env]\n_.source = \"src.sh\"\n\n[wrappers.cargo]\ncommand = \"env\"\n",
    )?;
    checkout.git(&["add", "."])?;

    let mise = mise_binary()?;
    let mut control = Command::new(&mise);
    control
        .args(["exec", "--", "true"])
        .env("MISE_TRUSTED_CONFIG_PATHS", checkout.path())
        .current_dir(checkout.path())
        .output()?;
    assert!(
        marker.exists(),
        "control: mise must run the sourced script when it trusts the repository"
    );
    fs::remove_file(&marker)?;

    check_metadata(checkout.path())?;
    assert!(!marker.exists(), "the repository's mise config ran");
    Ok(())
}

#[test]
fn check_metadata_succeeds_under_mise_shim_path_and_ignores_repo_mise() -> TestResult {
    let channel = own_channel()?;
    for (name, use_cargo_home) in [("cargo-home", true), ("shim-only", false)] {
        let env = MiseShimEnv::new(name, &channel, use_cargo_home)?;
        let checkout = Checkout::new(name)?;
        let source_marker = checkout.path().join("source-ran");
        let wrapper_marker = checkout.path().join("wrapper-ran");
        checkout.write("src.sh", &format!("touch '{}'\n", source_marker.display()))?;
        let wrapper = write_wrapper(checkout.path(), &wrapper_marker)?;
        checkout.write(
            "mise.toml",
            &format!(
                "[tools]\nrust = \"{channel}\"\n[env]\n_.source = \"src.sh\"\n[wrappers.cargo]\ncommand = \"{}\"\n",
                wrapper.display()
            ),
        )?;
        checkout.git(&["add", "."])?;
        let output = env.run_check_metadata(checkout.path())?;
        assert!(
            output.status.success(),
            "{name}: stderr={}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(!source_marker.exists(), "{name}: sourced repo script ran");
        assert!(!wrapper_marker.exists(), "{name}: repo cargo wrapper ran");
    }
    Ok(())
}

#[test]
fn check_metadata_under_mise_shim_supports_toolchain_channel_and_fails_on_drift_or_bad_pin()
-> TestResult {
    let channel = own_channel()?;
    let env = MiseShimEnv::new("channel", &channel, false)?;

    let tc_repo = Checkout::new("tc-only")?;
    tc_repo.write(
        "rust-toolchain.toml",
        &format!("[toolchain]\nchannel = \"{channel}\"\n"),
    )?;
    tc_repo.git(&["add", "."])?;
    let output = env.run_check_metadata(tc_repo.path())?;
    assert!(
        output.status.success(),
        "rust-toolchain.toml fallback failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    tc_repo.write("tests/x.rs", "fn main() {}\n")?;
    tc_repo.git(&["add", "."])?;
    let drift = env.run_check_metadata(tc_repo.path())?;
    assert!(!drift.status.success(), "drift passed under mise-shim PATH");

    for (label, mise_toml) in [
        ("unpinned", ""),
        ("unsafe-flag", "[tools]\nrust = \"--bad\"\n"),
        ("unsafe-path", "[tools]\nrust = \"/tmp/evil\"\n"),
    ] {
        let bad = Checkout::new(label)?;
        bad.write("mise.toml", mise_toml)?;
        bad.git(&["add", "."])?;
        let out = env.run_check_metadata(bad.path())?;
        assert!(
            !out.status.success(),
            "{label} succeeded without a safe pin"
        );
    }
    Ok(())
}
