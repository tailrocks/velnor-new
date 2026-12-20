// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};

use crate::golden::samples;
use crate::io_git::git;
use crate::io_release_symlink::run;
use crate::release_symlink::{Scratch, copy_tree};

type TestResult = Result<(), Box<dyn Error>>;

const SAMPLE: &str = "release-bin-build-setup";
const SCRIPT: &str = "ci/native-libs.sh";
const BODY: &str = "#!/usr/bin/env bash\n";

fn ruleset_of(repo: &Path) -> Result<(Option<i32>, String), Box<dyn Error>> {
    let output = run(repo)?;
    Ok((
        output.status.code(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    ))
}

fn assert_refused(repo: &Path, what: &str) -> TestResult {
    let (code, stderr) = ruleset_of(repo)?;
    assert_eq!(code, Some(2), "{what}: {stderr}");
    assert!(
        stderr.contains("which is not a tracked regular file"),
        "{what}: {stderr}"
    );
    Ok(())
}

fn commit(repo: &Path) -> TestResult {
    git(
        repo,
        &[
            "-c",
            "user.name=velnor",
            "-c",
            "user.email=velnor@example.com",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "--quiet",
            "--message",
            "setup",
        ],
    )
}

fn staged(name: &str) -> Result<(Scratch, PathBuf), Box<dyn Error>> {
    let repo =
        Scratch(std::env::temp_dir().join(format!("velnor-gen-{name}-{}", std::process::id())));
    fs::remove_dir_all(&repo.0).ok();
    copy_tree(&samples().join(SAMPLE).join("view"), &repo.0)?;
    fs::remove_file(repo.0.join("Cargo.toml"))?;
    fs::remove_file(repo.0.join("Cargo.lock"))?;
    fs::create_dir_all(repo.0.join("ci"))?;
    let script = repo.0.join(SCRIPT);
    fs::write(&script, BODY)?;
    git(&repo.0, &["init", "--quiet"])?;
    git(&repo.0, &["add", "--all"])?;
    Ok((repo, script))
}

fn repository(name: &str) -> Result<(Scratch, PathBuf), Box<dyn Error>> {
    let (repo, script) = staged(name)?;
    git(&repo.0, &["rm", "--quiet", "--cached", SCRIPT])?;
    commit(&repo.0)?;
    Ok((repo, script))
}

#[test]
fn release_build_setup_that_git_does_not_commit_as_a_regular_file_is_refused_in_a_real_repository()
-> TestResult {
    let (repo, script) = repository("build-setup-repo")?;
    assert_refused(&repo.0, "untracked")?;
    git(&repo.0, &["add", "--intent-to-add", SCRIPT])?;
    assert_refused(&repo.0, "intent to add")?;
    git(&repo.0, &["add", SCRIPT])?;
    commit(&repo.0)?;
    let (code, stderr) = ruleset_of(&repo.0)?;
    assert_eq!(code, Some(0), "committed: {stderr}");
    git(&repo.0, &["rm", "--quiet", "--cached", "--force", SCRIPT])?;
    fs::remove_file(&script)?;
    symlink("../Cargo.toml", &script)?;
    git(&repo.0, &["add", SCRIPT])?;
    assert_refused(&repo.0, "symlink")?;
    git(&repo.0, &["rm", "--quiet", "--cached", "--force", SCRIPT])?;
    fs::remove_file(&script)?;
    git(
        &repo.0,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{},{SCRIPT}", "1".repeat(40)),
        ],
    )?;
    assert_refused(&repo.0, "gitlink")?;
    Ok(())
}

#[test]
fn release_build_setup_staged_but_not_committed_is_refused_in_a_real_repository() -> TestResult {
    let (repo, _) = repository("build-setup-staged")?;
    git(&repo.0, &["add", SCRIPT])?;
    assert_refused(&repo.0, "staged but not committed")
}

#[test]
fn release_build_setup_in_a_repository_without_commits_is_refused() -> TestResult {
    let (repo, _) = staged("build-setup-unborn")?;
    assert_refused(&repo.0, "staged in a repository without commits")
}

#[test]
fn release_build_setup_committed_as_an_executable_file_is_accepted() -> TestResult {
    let (repo, script) = repository("build-setup-executable")?;
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755))?;
    git(&repo.0, &["add", SCRIPT])?;
    commit(&repo.0)?;
    let (code, stderr) = ruleset_of(&repo.0)?;
    assert_eq!(code, Some(0), "executable: {stderr}");
    Ok(())
}

#[test]
fn release_build_setup_regular_in_the_index_but_a_symlink_in_head_is_refused_in_a_real_repository()
-> TestResult {
    let (repo, script) = repository("build-setup-head-symlink")?;
    fs::remove_file(&script)?;
    symlink("../Cargo.toml", &script)?;
    git(&repo.0, &["add", SCRIPT])?;
    commit(&repo.0)?;
    fs::remove_file(&script)?;
    fs::write(&script, BODY)?;
    git(&repo.0, &["add", SCRIPT])?;
    assert_refused(&repo.0, "regular in the index, symlink in HEAD")
}
