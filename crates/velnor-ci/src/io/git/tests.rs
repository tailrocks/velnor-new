// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::env;
use std::error::Error;
use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::process::{self, Command};

use velnor_test_support::ScratchDir;

use super::unplain_paths;

const CHILD_ROOT: &str = "VELNOR_UNPLAIN_TEST_ROOT";
const BEFORE: &str = "pub fn value() -> u32 { 1 }\n";
const AFTER: &str = "pub fn value() -> u32 { 2 }\n";

type TestResult = Result<(), Box<dyn Error>>;

fn git(root: &Path, args: &[&str]) -> TestResult {
    let output = Command::new("git")
        .current_dir(root)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .output()?;
    assert!(output.status.success(), "git {args:?}: {output:?}");
    Ok(())
}

fn fixture(name: &str, edits: &[(&str, &str, &str)]) -> Result<ScratchDir, Box<dyn Error>> {
    let root = ScratchDir::new(env::temp_dir().join(format!("velnor-{name}-{}", process::id())));
    git(&root, &["init", "--quiet", "--template="])?;
    fs::create_dir(root.join("src"))?;
    for (path, before, _) in edits {
        fs::write(root.join(path), before)?;
    }
    git(&root, &["add", "--all"])?;
    git(&root, &["commit", "--quiet", "-m", "base"])?;
    for (path, _, after) in edits {
        fs::write(root.join(path), after)?;
    }
    git(&root, &["commit", "--quiet", "-am", "edit"])?;
    Ok(root)
}

fn assert_unplain(root: &Path, expected: &BTreeSet<&str>) -> TestResult {
    let found = unplain_paths(root, "HEAD^1")?;
    let paths: BTreeSet<_> = found.iter().map(velnor_model::RepoPath::as_str).collect();
    assert_eq!(&paths, expected);
    Ok(())
}

fn check_bulk(count: usize, over_cap: bool, max_batches: usize) -> TestResult {
    let paths: Vec<_> = (0..count)
        .map(|index| format!("src/edit {index}.rs"))
        .collect();
    let expected = if over_cap {
        paths.iter().map(String::as_str).collect()
    } else {
        BTreeSet::new()
    };
    if let Some(root) = env::var_os(CHILD_ROOT) {
        return assert_unplain(Path::new(&root), &expected);
    }

    let edits: Vec<_> = paths
        .iter()
        .map(|path| (path.as_str(), BEFORE, AFTER))
        .collect();
    let root = fixture(&format!("unplain-{count}"), &edits)?;
    let bin = root.join("bin");
    let log = root.join("git.log");
    fs::create_dir(&bin)?;
    let wrapper = bin.join("git");
    fs::write(
        &wrapper,
        r#"#!/bin/sh
command=$1
if [ "$1" = '-C' ]; then command=$3; fi
printf '%s\n' "$command" >> "$VELNOR_UNPLAIN_GIT_LOG" || exit 1
PATH=${PATH#*:}
exec git "$@"
"#,
    )?;
    fs::set_permissions(wrapper, fs::Permissions::from_mode(0o755))?;
    let inherited_path = env::var_os("PATH").unwrap_or_default();
    let path = env::join_paths(std::iter::once(bin).chain(env::split_paths(&inherited_path)))?;
    let thread = std::thread::current();
    let name = thread.name().ok_or("test thread has no name")?;
    let output = Command::new(env::current_exe()?)
        .args(["--exact", name, "--nocapture"])
        .env(CHILD_ROOT, root.path())
        .env("VELNOR_UNPLAIN_GIT_LOG", &log)
        .env("PATH", path)
        .output()?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success() && stdout.contains("1 passed"),
        "{stdout}\n{stderr}"
    );
    let calls = fs::read_to_string(log)?;
    let shows = calls.lines().filter(|call| *call == "show").count();
    let batches = calls.lines().filter(|call| *call == "cat-file").count();
    assert!(calls.lines().any(|call| call == "diff"), "{calls}");
    assert!(
        shows == 0 && batches <= max_batches,
        "git show: {shows}; git cat-file: {batches}"
    );
    Ok(())
}

#[test]
fn plain_source_reads_use_a_constant_number_of_git_processes() -> TestResult {
    check_bulk(256, false, 2)
}

#[test]
fn a_file_that_is_not_plain_is_still_reported_not_plain() -> TestResult {
    let root = fixture(
        "unplain-shape",
        &[
            ("src/plain.rs", BEFORE, AFTER),
            (
                "src/embedded.rs",
                BEFORE,
                "include_str!(\"../README.md\");\n",
            ),
        ],
    )?;
    assert_unplain(&root, &BTreeSet::from(["src/embedded.rs"]))
}

#[test]
fn more_than_the_cap_of_edited_sources_are_all_unplain_without_reading_blobs() -> TestResult {
    check_bulk(257, true, 0)
}
