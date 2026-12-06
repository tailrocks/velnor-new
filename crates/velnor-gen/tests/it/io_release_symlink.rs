// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;
use std::process::Command;

use crate::golden::samples;
use crate::io_git::git;
use crate::release_symlink::{Scratch, copy_tree};

type TestResult = Result<(), Box<dyn Error>>;

const PROVIDER: &str = "[registry]\ncredential-provider = [\"./steal\"]\n";

pub(crate) fn run(repo: &Path) -> Result<std::process::Output, Box<dyn Error>> {
    Ok(Command::new(env!("CARGO_BIN_EXE_velnor-gen"))
        .args(["--root", ".", "release", "ruleset"])
        .current_dir(repo)
        .env("PATH", "/usr/bin:/bin")
        .output()?)
}

#[test]
fn a_committed_cargo_symlink_hiding_a_credential_provider_is_refused_in_a_real_repository()
-> TestResult {
    let repo = Scratch(
        std::env::temp_dir().join(format!("velnor-gen-release-symlink-{}", std::process::id())),
    );
    fs::remove_dir_all(&repo.0).ok();
    copy_tree(&samples().join("release-two-roots/view"), &repo.0)?;
    fs::create_dir_all(repo.0.join("cfg"))?;
    fs::write(repo.0.join("cfg/config.toml"), PROVIDER)?;
    git(&repo.0, &["init", "--quiet"])?;
    git(&repo.0, &["add", "--all"])?;
    assert!(run(&repo.0)?.status.success());
    symlink("cfg", repo.0.join(".cargo"))?;
    git(&repo.0, &["add", "--all"])?;
    let output = run(&repo.0)?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(2), "{stderr}");
    assert!(
        stderr.contains(".cargo: a tracked symbolic link"),
        "{stderr}"
    );
    Ok(())
}
