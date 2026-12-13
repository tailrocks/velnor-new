// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::fs;

use crate::golden::samples;
use crate::io_git::git;
use crate::io_release_symlink::run;
use crate::release_symlink::{Scratch, copy_tree};

type TestResult = Result<(), Box<dyn Error>>;

#[test]
fn a_root_toolchain_taken_from_a_path_is_refused_in_a_real_repository() -> TestResult {
    let repo = Scratch(std::env::temp_dir().join(format!(
        "velnor-gen-nested-toolchain-{}",
        std::process::id()
    )));
    fs::remove_dir_all(&repo.0).ok();
    copy_tree(&samples().join("release-two-roots/view"), &repo.0)?;
    fs::write(
        repo.0.join("rust-toolchain.toml"),
        "[toolchain]\npath = \"/work/tc\"\n",
    )?;
    git(&repo.0, &["init", "--quiet"])?;
    git(&repo.0, &["add", "--all"])?;
    let output = run(&repo.0)?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(2), "{stderr}");
    assert!(stderr.contains("rust-toolchain.toml"), "{stderr}");
    Ok(())
}
