// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::facts::TestResult;
use crate::pipeline::view;
use velnor_gen::{GenerateError, expected_files};
use velnor_model::{MISE_BINARIES, MISE_VERSION, MISE_VERSION_PATH, RepoPath};

const LOCK: RepoPath = RepoPath::from_static("mise.lock");

fn with_lock_line(
    line: Option<String>,
) -> Result<velnor_model::RepoView, Box<dyn std::error::Error>> {
    let mut repo = view(&["Cargo.toml"], None)?;
    let tools = String::from_utf8(repo.files.remove(&LOCK).ok_or("view has no mise.lock")?)?;
    let text = line.map_or(tools.clone(), |line| format!("{line}\n{tools}"));
    repo.files.insert(LOCK, text.into_bytes());
    Ok(repo)
}

fn with_lock(format: Option<u32>) -> Result<velnor_model::RepoView, Box<dyn std::error::Error>> {
    with_lock_line(format.map(|n| format!("lockfile_version = {n}")))
}

fn pinned_format() -> Result<u32, Box<dyn std::error::Error>> {
    Ok(MISE_BINARIES
        .iter()
        .find(|binary| binary.version == MISE_VERSION)
        .ok_or("default pin has no row")?
        .max_lock_format)
}

#[test]
fn a_lock_newer_than_the_pinned_mise_reads_is_refused_with_the_fix() -> TestResult {
    let max = pinned_format()?;
    let repo = with_lock(Some(max + 1))?;
    let error = expected_files(&repo).err().ok_or("accepted a newer lock")?;
    let GenerateError::MiseLockTooNew {
        found,
        max: reported,
        mise,
        ..
    } = error
    else {
        return Err(format!("{error:?}").into());
    };
    assert_eq!(found, i64::from(max) + 1);
    assert_eq!(reported, max);
    assert_eq!(mise, MISE_VERSION);
    Ok(())
}

#[test]
fn a_string_or_negative_lockfile_version_is_refused() -> TestResult {
    for value in ["\"5\"", "-1", "4.5"] {
        let repo = with_lock_line(Some(format!("lockfile_version = {value}")))?;
        let error = expected_files(&repo).err().ok_or("accepted a bad format")?;
        assert!(
            matches!(error, GenerateError::MiseLockFormatInvalid),
            "{value}: {error:?}"
        );
    }
    Ok(())
}

#[test]
fn a_lock_at_or_below_the_pinned_format_or_without_one_passes() -> TestResult {
    let max = pinned_format()?;
    for format in [Some(max), Some(3), None] {
        expected_files(&with_lock(format)?)?;
    }
    Ok(())
}

#[test]
fn a_repository_without_a_lock_is_unaffected() -> TestResult {
    expected_files(&view(&["Cargo.toml"], None)?)?;
    Ok(())
}

#[test]
fn a_tracked_newer_pin_raises_the_accepted_format() -> TestResult {
    let mut repo = with_lock(Some(5))?;
    assert!(expected_files(&repo).is_err());
    repo.tracked_paths.insert(MISE_VERSION_PATH);
    repo.files.insert(MISE_VERSION_PATH, b"2026.12.0".to_vec());
    expected_files(&repo)?;
    Ok(())
}
