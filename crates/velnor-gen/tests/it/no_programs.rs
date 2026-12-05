// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Command;

#[test]
fn no_program_can_be_started_by_a_test() {
    // The no-programs wrapper in .config/nextest.toml sets PATH=/nonexistent.
    // Plain `cargo test` has no wrapper, so the check cannot hold there and is
    // skipped. Under nextest a missing wrapper is a failure.
    if std::env::var_os("PATH").as_deref() != Some(std::ffi::OsStr::new("/nonexistent")) {
        assert!(
            std::env::var_os("NEXTEST").is_none(),
            "nextest ran this test without the no-programs wrapper"
        );
        eprintln!("skipped: needs `cargo nextest run` (the no-programs wrapper sets PATH)");
        return;
    }
    for program in ["git", "cargo", "sh"] {
        let error = Command::new(program)
            .arg("--version")
            .output()
            .err()
            .unwrap_or_else(|| unreachable!("{program} started"));
        assert_eq!(error.kind(), ErrorKind::NotFound, "{program}");
    }
}

fn is_io_module(path: &Path) -> bool {
    path.components().any(|part| {
        let name = part.as_os_str().to_string_lossy();
        let stem = name.strip_suffix(".rs").unwrap_or(&name);
        stem == "io" || stem.starts_with("io_")
    })
}

fn names_git(text: &str) -> bool {
    text.contains("\"git\"")
        || text.contains("/git\"")
        || text.contains("io_git::")
        || text.match_indices("git(").any(|(at, _)| {
            !text[..at].ends_with(|before: char| before.is_alphanumeric() || before == '_')
        })
}

fn sources(directory: &Path, found: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in fs::read_dir(directory)? {
        let path = entry?.path();
        if path.is_dir() {
            sources(&path, found)?;
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            found.push(path);
        }
    }
    Ok(())
}

#[test]
fn only_io_test_modules_start_git() -> Result<(), Box<dyn std::error::Error>> {
    let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/it");
    let mut files = Vec::new();
    sources(&tests, &mut files)?;
    assert!(!files.is_empty());
    let mut offenders = Vec::new();
    for file in files {
        let relative = file.strip_prefix(&tests)?;
        if is_io_module(relative) || relative == Path::new("no_programs.rs") {
            continue;
        }
        if names_git(&fs::read_to_string(&file)?) {
            offenders.push(relative.display().to_string());
        }
    }
    assert!(
        offenders.is_empty(),
        "tests start git outside an io_ module: {offenders:?}"
    );
    Ok(())
}
