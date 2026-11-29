// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::error::Error;
use std::io::Write as _;
use std::process::Command;

use serde_json::Value;
use velnor_gen::expected_over;
use velnor_model::{JOB_AUTHORITY_INVENTORY_PATH, RepoPath};
use velnor_rust::sha256_hex;

use super::job_authority_identity::{tree_view, written_tree};
use super::{Fixture, WORKFLOW, fixture, git, text};
use crate::facts::TestResult;

fn blob(fixture: &Fixture) -> Result<Vec<u8>, Box<dyn Error>> {
    let output = Command::new(crate::setup_action::program("git"))
        .args(["cat-file", "blob", &format!(":{WORKFLOW}")])
        .current_dir(fixture.repo())
        .output()?;
    assert!(output.status.success(), "{}", text(&output.stderr));
    Ok(output.stdout)
}

fn checked_out_as_crlf(fixture: &Fixture) -> TestResult {
    fixture.write(".gitattributes", ".github/workflows/*.yml text eol=crlf\n")?;
    git(&fixture.repo(), &["add", "--all"])?;
    std::fs::remove_file(fixture.repo().join(WORKFLOW))?;
    git(&fixture.repo(), &["checkout", "--", WORKFLOW])?;
    assert!(fixture.read(WORKFLOW)?.contains("\r\n"));
    Ok(())
}

#[test]
fn an_eol_converting_checkout_hashes_the_bytes_git_stores() -> TestResult {
    let fixture = fixture()?;
    written_tree(&fixture)?;
    checked_out_as_crlf(&fixture)?;
    let stored = blob(&fixture)?;
    assert!(!stored.contains(&b'\r'));
    let output = fixture.velnor_gen("check")?;
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    let inventory: Value =
        serde_json::from_str(&fixture.read(JOB_AUTHORITY_INVENTORY_PATH.as_str())?)?;
    assert_eq!(
        inventory["workflows"][0]["content_sha256"],
        sha256_hex(&stored)
    );
    Ok(())
}

#[test]
fn crlf_bytes_that_git_does_not_store_are_refused_naming_the_file() -> TestResult {
    let fixture = fixture()?;
    written_tree(&fixture)?;
    checked_out_as_crlf(&fixture)?;
    git(&fixture.repo(), &["rm", "--cached", "--quiet", WORKFLOW])?;
    let output = fixture.velnor_gen("check")?;
    let stderr = text(&output.stderr);
    assert_eq!(output.status.code(), Some(2), "{stderr}");
    assert!(stderr.contains(WORKFLOW), "{stderr}");
    assert!(stderr.contains("git stores"), "{stderr}");
    Ok(())
}

fn stage_exactly(fixture: &Fixture, mode: &str, bytes: &[u8]) -> TestResult {
    let mut hash = Command::new(crate::setup_action::program("git"))
        .args(["hash-object", "-w", "--no-filters", "--stdin"])
        .current_dir(fixture.repo())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()?;
    hash.stdin.take().ok_or("no stdin")?.write_all(bytes)?;
    let object = text(&hash.wait_with_output()?.stdout);
    let cacheinfo = format!("{mode},{},{WORKFLOW}", object.trim());
    git(
        &fixture.repo(),
        &["update-index", "--add", "--cacheinfo", &cacheinfo],
    )
}

#[test]
fn a_stale_crlf_index_blob_under_an_lf_worktree_hashes_the_blob() -> TestResult {
    let fixture = fixture()?;
    written_tree(&fixture)?;
    let lf = fixture.read(WORKFLOW)?;
    let stored = lf.replace('\n', "\r\n").into_bytes();
    let view = tree_view(&fixture)?;
    stage_exactly(&fixture, "100644", &stored)?;
    let on_disk = BTreeMap::from([(RepoPath::new(WORKFLOW)?, stored.clone())]);
    let (files, _) = expected_over(&view, &on_disk)?;
    let inventory = &files[&JOB_AUTHORITY_INVENTORY_PATH];
    assert!(inventory.contains(&sha256_hex(&stored)));
    fixture.write(JOB_AUTHORITY_INVENTORY_PATH.as_str(), inventory)?;
    git(
        &fixture.repo(),
        &["add", JOB_AUTHORITY_INVENTORY_PATH.as_str()],
    )?;
    let output = fixture.velnor_gen("check")?;
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    Ok(())
}

#[test]
fn a_symlink_index_entry_under_a_regular_worktree_file_is_refused_naming_the_file() -> TestResult {
    let fixture = fixture()?;
    written_tree(&fixture)?;
    stage_exactly(&fixture, "120000", fixture.read(WORKFLOW)?.as_bytes())?;
    let output = fixture.velnor_gen("check")?;
    let stderr = text(&output.stderr);
    assert_eq!(output.status.code(), Some(2), "{stderr}");
    assert!(stderr.contains(WORKFLOW), "{stderr}");
    assert!(stderr.contains("git stores"), "{stderr}");
    Ok(())
}

#[test]
fn an_unstaged_workflow_edit_is_refused_with_a_hint_that_stages_it() -> TestResult {
    let fixture = fixture()?;
    written_tree(&fixture)?;
    fixture.write(WORKFLOW, &format!("{}# edited\n", fixture.read(WORKFLOW)?))?;
    let output = fixture.velnor_gen("check")?;
    let stderr = text(&output.stderr);
    assert_eq!(output.status.code(), Some(2), "{stderr}");
    assert!(
        stderr.contains(&format!("`git add {WORKFLOW}`")),
        "{stderr}"
    );
    assert!(!stderr.contains("`velnor-gen generate`"), "{stderr}");
    git(&fixture.repo(), &["add", WORKFLOW])?;
    let staged = fixture.velnor_gen("check")?;
    let staged_stderr = text(&staged.stderr);
    assert!(
        staged.status.code() != Some(2) || !staged_stderr.contains("git stores"),
        "{staged_stderr}"
    );
    Ok(())
}

fn replace_stage_zero_with_conflict(fixture: &Fixture) -> TestResult {
    let program = crate::setup_action::program("git");
    let spec = format!(":{WORKFLOW}");
    let rev = Command::new(&program)
        .args(["rev-parse", &spec])
        .current_dir(fixture.repo())
        .output()?;
    let object = text(&rev.stdout);
    let object = object.trim();
    let lines = format!(
        "0 0000000000000000000000000000000000000000\t{WORKFLOW}\n\
         100644 {object} 2\t{WORKFLOW}\n\
         100644 {object} 3\t{WORKFLOW}\n"
    );
    let mut update = Command::new(&program)
        .args(["update-index", "--index-info"])
        .current_dir(fixture.repo())
        .stdin(std::process::Stdio::piped())
        .spawn()?;
    update
        .stdin
        .take()
        .ok_or("no stdin")?
        .write_all(lines.as_bytes())?;
    assert!(update.wait()?.success());
    Ok(())
}

#[test]
fn an_unmerged_index_entry_under_a_regular_worktree_file_is_refused_naming_the_file() -> TestResult
{
    let fixture = fixture()?;
    written_tree(&fixture)?;
    replace_stage_zero_with_conflict(&fixture)?;
    let output = fixture.velnor_gen("check")?;
    let stderr = text(&output.stderr);
    assert_eq!(output.status.code(), Some(2), "{stderr}");
    assert!(stderr.contains(WORKFLOW), "{stderr}");
    assert!(stderr.contains("git stores"), "{stderr}");
    Ok(())
}
