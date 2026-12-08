// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::super::Repo;
use super::targets::{
    NESTED_ROOT, NESTED_TARGET, NESTED_TARGET_RELATIVE, nested_report, nested_repository_input,
    restore_nested, run_nested_cargo,
};
use std::fs;
use std::process::Command;
use velnor_ci::inputs::witness_file;

type ResultTest = Result<(), Box<dyn std::error::Error>>;

#[test]
fn nested_listed_compile_input_removed_after_restore_is_reported() -> ResultTest {
    let (repo, root, scope_cache, _scope_cache_repo) = nested_repository_input()?;
    let target = repo.root().join(NESTED_TARGET);
    fs::remove_file(root.join("listed-input.txt"))?;
    run_nested_cargo(&repo, &root, &target)?;
    let saved = Command::new(env!("CARGO_BIN_EXE_velnor-ci"))
        .args([
            "inputs",
            "save",
            "--target-dir",
            NESTED_TARGET_RELATIVE,
            "--scope-cache",
        ])
        .arg(&scope_cache)
        .current_dir(&root)
        .env("GITHUB_JOB", "rust")
        .output()?;
    assert!(!saved.status.success(), "{saved:?}");
    let error = format!(
        "{}{}",
        String::from_utf8_lossy(&saved.stdout),
        String::from_utf8_lossy(&saved.stderr)
    );
    assert!(
        error.contains(&format!(
            "cannot reuse input scopes: input {NESTED_ROOT}/listed-input.txt changed after detection"
        )),
        "{error}"
    );
    let metrics = nested_report(&repo)?;
    assert!(
        metrics.verification_errors.iter().any(|line| {
            line.contains(&format!(
                "{NESTED_ROOT}: restored input witness is missing or changed during Cargo"
            ))
        }),
        "{metrics:?}"
    );
    Ok(())
}

#[test]
fn identical_nested_rerestore_is_not_reported() -> ResultTest {
    let (repo, root, scope_cache, _scope_cache_repo) = nested_repository_input()?;
    let target = repo.root().join(NESTED_TARGET);
    let witness_path = target.join(witness_file(&format!("{NESTED_ROOT}/")));
    let original = fs::read(&witness_path)?;
    restore_nested(&repo, &root, &target, &scope_cache)?;
    assert_eq!(fs::read(&witness_path)?, original);
    run_nested_cargo(&repo, &root, &target)?;
    let saved = Command::new(env!("CARGO_BIN_EXE_velnor-ci"))
        .args([
            "inputs",
            "save",
            "--target-dir",
            NESTED_TARGET_RELATIVE,
            "--scope-cache",
        ])
        .arg(&scope_cache)
        .current_dir(&root)
        .env("GITHUB_JOB", "rust")
        .output()?;
    assert!(saved.status.success(), "{saved:?}");
    let metrics = nested_report(&repo)?;
    assert!(metrics.verification_errors.is_empty(), "{metrics:?}");
    Ok(())
}
