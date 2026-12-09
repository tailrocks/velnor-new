// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::error::Error;
use std::fs;

use velnor_model::RepoPath;

use crate::golden::samples;
use crate::io_git::git;
use crate::io_release_symlink::run;
use crate::release_symlink::{Scratch, copy_tree};

type TestResult = Result<(), Box<dyn Error>>;

#[test]
fn the_binary_prints_the_golden_ruleset_for_a_repository_that_holds_the_sample() -> TestResult {
    let repo =
        Scratch(std::env::temp_dir().join(format!("velnor-gen-ruleset-{}", std::process::id())));
    fs::remove_dir_all(&repo.0).ok();
    copy_tree(&samples().join("release-two-roots/view"), &repo.0)?;
    git(&repo.0, &["init", "--quiet"])?;
    git(&repo.0, &["add", "--all"])?;
    let output = run(&repo.0)?;
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8(output.stdout)?,
        fs::read_to_string(samples().join("release-two-roots/ruleset.json"))?
    );
    let paths: BTreeSet<String> = [".velnor/release.toml", "release-plz.toml"]
        .map(str::to_owned)
        .into();
    for path in &paths {
        assert!(
            repo.0.join(RepoPath::new(path)?.as_str()).is_file(),
            "{path}"
        );
    }
    Ok(())
}
