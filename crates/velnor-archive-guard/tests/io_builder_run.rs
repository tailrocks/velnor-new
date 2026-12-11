// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

mod fake_mise;

use std::error::Error;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use fake_mise::FAKE_MISE;

const REPOSITORY: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
const NATIVE_GUARD: &str = env!("CARGO_BIN_EXE_velnor-archive-guard");
const FILES: [&str; 14] = [
    "Cargo.toml",
    "Cargo.lock",
    ".mise-version",
    ".velnor/version-policy.toml",
    "crates/velnor-archive-guard/Cargo.toml",
    "crates/velnor-archive-guard/build.rs",
    "crates/velnor-archive-guard/build_support/archive_guard_inputs.rs",
    "crates/velnor-archive-guard/build_support/archive_guard_inputs_filesystem.rs",
    "crates/velnor-archive-guard/build_support/archive_guard_inputs_filesystem_tests.rs",
    "crates/velnor-archive-guard/build_support/archive_guard_watch.rs",
    "crates/velnor-runner-image-manifest/Cargo.toml",
    "scripts/build-owned-archive-guard.sh",
    "scripts/generator-release/cargo-source-handoff.sh",
    "scripts/generator-release/cargo-git-handoff.py",
];
const SCRIPTS: [&str; 3] = [
    "scripts/archive-guard-inputs.txt",
    "scripts/archive-guard-build-namespace.sh",
    "scripts/check-owned-archive-guard-sources.sh",
];
const TREES: [&str; 2] = [
    "crates/velnor-archive-guard/src",
    "crates/velnor-runner-image-manifest/src",
];

type TestResult = Result<(), Box<dyn Error>>;

struct Case {
    _root: tempfile::TempDir,
    home: PathBuf,
    tool_bin: PathBuf,
    checkout: PathBuf,
}

fn copy_tree(from: &Path, to: &Path) -> TestResult {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

fn copy_file(relative: &str, checkout: &Path) -> TestResult {
    let target = checkout.join(relative);
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::copy(Path::new(REPOSITORY).join(relative), &target)?;
    fs::set_permissions(&target, fs::Permissions::from_mode(0o644))?;
    Ok(())
}

fn policy_rust() -> Result<String, Box<dyn Error>> {
    let policy = fs::read_to_string(Path::new(REPOSITORY).join(".velnor/version-policy.toml"))?;
    let mut in_tools = false;
    for line in policy.lines() {
        if line.starts_with('[') {
            in_tools = line == "[tools]";
        } else if in_tools && let Some(rest) = line.strip_prefix("rust = \"") {
            return Ok(rest.trim_end_matches('"').to_owned());
        }
    }
    Err("the policy pins no rust in [tools]".into())
}

fn write_executable(path: &Path, text: &str) -> TestResult {
    fs::write(path, text)?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    Ok(())
}

impl Case {
    fn new(reported_rust: &str) -> Result<Self, Box<dyn Error>> {
        let root = tempfile::tempdir()?;
        let base = fs::canonicalize(root.path())?;
        let home = base.join("home");
        let tool_bin = base.join("tool-bin");
        let checkout = base.join("checkout");
        for directory in [&home, &tool_bin, &checkout] {
            fs::create_dir(directory)?;
            fs::set_permissions(directory, fs::Permissions::from_mode(0o700))?;
        }
        for relative in FILES.iter().chain(SCRIPTS.iter()) {
            copy_file(relative, &checkout)?;
        }
        for tree in TREES {
            copy_tree(&Path::new(REPOSITORY).join(tree), &checkout.join(tree))?;
        }
        fs::copy(
            Path::new(REPOSITORY).join(".mise-version"),
            tool_bin.join("pinned-mise-version"),
        )?;
        fs::write(tool_bin.join("pinned-rust-version"), reported_rust)?;
        write_executable(&tool_bin.join("mise"), FAKE_MISE)?;
        write_executable(
            &tool_bin.join("python3"),
            "#!/usr/bin/env bash\nprintf 'unexpected interpreter invocation\\n' >>\"$(dirname -- \"$0\")/python-invocations\"\nexit 97\n",
        )?;
        fs::copy(NATIVE_GUARD, tool_bin.join("native-guard"))?;
        fs::set_permissions(
            tool_bin.join("native-guard"),
            fs::Permissions::from_mode(0o700),
        )?;
        Ok(Self {
            _root: root,
            home,
            tool_bin,
            checkout,
        })
    }

    fn run(&self) -> Result<Output, Box<dyn Error>> {
        let path = format!("{}:/usr/bin:/bin", self.tool_bin.display());
        Ok(Command::new("/bin/bash")
            .arg(self.checkout.join("scripts/build-owned-archive-guard.sh"))
            .env_clear()
            .env("HOME", &self.home)
            .env("PATH", path)
            .output()?)
    }

    fn recorded(&self, name: &str) -> Option<String> {
        fs::read_to_string(self.tool_bin.join(name)).ok()
    }

    fn fingerprint(&self) -> Result<String, Box<dyn Error>> {
        let output = Command::new(self.tool_bin.join("native-guard"))
            .arg("source-fingerprint")
            .arg(&self.checkout)
            .output()?;
        assert!(output.status.success());
        Ok(String::from_utf8(output.stdout)?.trim().to_owned())
    }
}

#[test]
fn the_builder_installs_a_guard_for_the_policy_rust_and_the_fingerprint_of_the_sources()
-> TestResult {
    let case = Case::new(&policy_rust()?)?;
    let output = case.run()?;
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let fingerprint = case.fingerprint()?;
    let installed = case
        .checkout
        .join(".velnor/archive-guard/bin/velnor-archive-guard");
    let reported = Command::new(&installed).arg("--fingerprint").output()?;
    assert_eq!(String::from_utf8(reported.stdout)?.trim(), fingerprint);
    let targets = case.recorded("build-targets").ok_or("no build ran")?;
    let targets: Vec<&str> = targets.lines().collect();
    assert_eq!(targets.len(), 2, "{targets:?}");
    let namespace = case
        .home
        .join(".cache/velnor/archive-guard/target")
        .join(format!("{fingerprint}-"));
    assert!(
        targets[1].starts_with(&namespace.display().to_string()),
        "{targets:?}"
    );
    assert_ne!(targets[0], targets[1]);
    assert!(case.recorded("python-invocations").is_none());
    Ok(())
}

#[test]
fn the_builder_refuses_a_compiler_that_is_not_the_policy_rust() -> TestResult {
    let policy = policy_rust()?;
    let wrong = if policy == "1.99.1" {
        "1.98.1"
    } else {
        "1.99.1"
    };
    let case = Case::new(wrong)?;
    let output = case.run()?;
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains(&format!(
            "archive guard build: unexpected compiler: rustc {wrong}"
        )),
        "{stderr}"
    );
    assert!(case.recorded("build-targets").is_none());
    assert!(
        !case
            .checkout
            .join(".velnor/archive-guard/bin/velnor-archive-guard")
            .exists()
    );
    Ok(())
}

#[test]
fn the_builder_refuses_a_local_cargo_root_outside_the_source_closure() -> TestResult {
    let case = Case::new(&policy_rust()?)?;
    fs::write(case.tool_bin.join("unexpected-local-root"), "")?;
    let output = case.run()?;
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    let expected = format!(
        "archive guard build: local Cargo dependency is outside the source closure: {}/crates/velnor-unexpected-root",
        case.checkout.display()
    );
    assert!(stderr.contains(&expected), "{stderr}");
    assert!(case.recorded("build-targets").is_none());
    Ok(())
}
