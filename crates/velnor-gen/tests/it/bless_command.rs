// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::SystemTime;

use velnor_gen::{expected_with_notes, release_ruleset};

use crate::golden::{load, samples};
use crate::golden_modes::copy;
use crate::io::TestResult;

const REFUSAL: &str = "bless refuses to run when CI or GITHUB_ACTIONS is set";
const GOLDEN_TEST: &str = "golden::every_sample_repository_renders_exactly_its_expected_files";
const WORKFLOW: &str = "expected/.github/workflows/ci.yml";

struct Root(PathBuf);

impl Root {
    fn with(tag: &str, names: &[&str]) -> Result<Self, Box<dyn std::error::Error>> {
        let path = std::env::temp_dir().join(format!("velnor-gen-bless-{tag}-{}", std::process::id()));
        if path.exists() {
            fs::remove_dir_all(&path)?;
        }
        for name in names {
            copy(&samples().join(name), &path.join("generator/samples").join(name))?;
        }
        Ok(Self(path))
    }

    fn samples(&self) -> PathBuf {
        self.0.join("generator/samples")
    }

    fn sample(&self, name: &str) -> PathBuf {
        self.samples().join(name)
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).ok();
    }
}

type Tree = BTreeMap<String, (Vec<u8>, SystemTime)>;

fn tree(root: &Path) -> Result<Tree, Box<dyn std::error::Error>> {
    let mut found = Tree::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(&dir)? {
            let path = entry?.path();
            if path.is_dir() {
                pending.push(path);
            } else {
                let key = path.strip_prefix(root)?.to_string_lossy().into_owned();
                found.insert(key, (fs::read(&path)?, fs::metadata(&path)?.modified()?));
            }
        }
    }
    Ok(found)
}

fn bless(root: &Root, set: &[(&str, &str)]) -> Result<Output, Box<dyn std::error::Error>> {
    let mut command = Command::new(env!("CARGO_BIN_EXE_velnor-gen"));
    command.arg("--root").arg(&root.0).arg("bless").env_remove("CI").env_remove("GITHUB_ACTIONS");
    for (name, value) in set {
        command.env(name, value);
    }
    Ok(command.output()?)
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn stale(root: &Root) -> TestResult {
    fs::write(root.sample("single-crate").join(WORKFLOW), "stale\n")?;
    fs::write(root.sample("single-crate/expected/orphan.txt"), "orphan\n")?;
    fs::write(root.sample("release-two-roots/ruleset.json"), "stale\n")?;
    fs::remove_file(root.sample("release-two-roots/expected/.github/workflows/release.yml"))?;
    Ok(())
}

#[test]
fn bless_is_refused_under_ci_and_changes_nothing() -> TestResult {
    for (name, value, other) in [
        ("CI", "true", "GITHUB_ACTIONS"),
        ("CI", "false", "GITHUB_ACTIONS"),
        ("CI", "1", "GITHUB_ACTIONS"),
        ("CI", "", "GITHUB_ACTIONS"),
        ("GITHUB_ACTIONS", "true", "CI"),
        ("GITHUB_ACTIONS", "false", "CI"),
        ("GITHUB_ACTIONS", "", "CI"),
    ] {
        let root = Root::with("refused", &["single-crate", "release-two-roots"])?;
        stale(&root)?;
        let before = tree(&root.0)?;
        let mut command = Command::new(env!("CARGO_BIN_EXE_velnor-gen"));
        let output = command.arg("--root").arg(&root.0).arg("bless").env_remove(other).env(name, value).output()?;
        assert_eq!(output.status.code(), Some(2), "{name}={value}: {}", stderr(&output));
        assert!(stderr(&output).contains(REFUSAL), "{name}={value}: {}", stderr(&output));
        assert_eq!(tree(&root.0)?, before, "{name}={value}: the tree changed");
    }
    Ok(())
}

#[test]
fn bless_rewrites_stale_missing_and_orphan_files_outside_ci() -> TestResult {
    let root = Root::with("rewrite", &["single-crate", "release-two-roots"])?;
    stale(&root)?;
    let output = bless(&root, &[])?;
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    for name in ["single-crate", "release-two-roots"] {
        let view = load(&root.sample(name))?;
        let (rendered, _) = expected_with_notes(&view)?;
        let on_disk: BTreeMap<String, Vec<u8>> =
            tree(&root.sample(name).join("expected"))?.into_iter().map(|(path, (bytes, _))| (path, bytes)).collect();
        let wanted: BTreeMap<String, Vec<u8>> =
            rendered.into_iter().map(|(path, text)| (path.as_str().to_owned(), text.into_bytes())).collect();
        assert_eq!(on_disk, wanted, "{name}");
        if name == "release-two-roots" {
            let ruleset = fs::read_to_string(root.sample(name).join("ruleset.json"))?;
            assert_eq!(ruleset, release_ruleset(&view)?);
        }
    }
    Ok(())
}

#[test]
fn a_second_bless_writes_nothing() -> TestResult {
    let root = Root::with("idempotent", &["single-crate", "release-two-roots"])?;
    stale(&root)?;
    assert_eq!(bless(&root, &[])?.status.code(), Some(0));
    let settled = tree(&root.0)?;
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let again = bless(&root, &[])?;
    assert_eq!(again.status.code(), Some(0), "{}", stderr(&again));
    assert!(String::from_utf8_lossy(&again.stdout).contains("samples are up to date"), "{}", String::from_utf8_lossy(&again.stdout));
    assert_eq!(tree(&root.0)?, settled, "a byte or a modification time changed");
    Ok(())
}

#[test]
fn a_leftover_temp_file_from_an_interrupted_write_is_removed_and_the_tree_converges() -> TestResult {
    let root = Root::with("interrupted", &["single-crate", "release-two-roots"])?;
    assert_eq!(bless(&root, &[])?.status.code(), Some(0));
    let settled = tree(&root.0)?;
    fs::write(root.sample("single-crate/expected/.github/workflows/.ci.yml.velnor-gen"), "half")?;
    fs::write(root.sample("release-two-roots/.ruleset.json.velnor-gen"), "half")?;
    fs::write(root.sample("release-two-roots/ruleset.json"), "stale\n")?;
    let output = bless(&root, &[])?;
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let leftovers = tree(&root.0)?;
    assert!(
        !leftovers.keys().any(|path| path.ends_with(".velnor-gen")),
        "an interrupted write left a temporary file behind"
    );
    assert_eq!(leftovers.keys().collect::<Vec<_>>(), settled.keys().collect::<Vec<_>>());
    for (path, (content, _)) in &leftovers {
        assert_eq!(content, &settled[path].0, "{path}");
    }
    Ok(())
}

#[test]
fn a_render_failure_in_any_sample_leaves_every_sample_unchanged() -> TestResult {
    let root = Root::with("all-or-nothing", &["single-crate", "release-bin"])?;
    fs::write(root.sample("release-bin/expected/.github/workflows/release.yml"), "stale\n")?;
    fs::write(root.sample("release-bin/expected/orphan.txt"), "orphan\n")?;
    fs::remove_dir_all(root.sample("single-crate/cargo-metadata"))?;
    let before = tree(&root.0)?;
    let output = bless(&root, &[])?;
    assert_ne!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(tree(&root.0)?, before, "a healthy sample was rewritten");
    Ok(())
}

#[test]
fn a_directory_in_a_removal_target_leaves_every_sample_unchanged() -> TestResult {
    let root = Root::with("remove-directory", &["release-two-roots"])?;
    assert_eq!(bless(&root, &[])?.status.code(), Some(0));
    fs::create_dir(root.sample("release-two-roots/.ruleset.json.velnor-gen"))?;
    fs::write(root.sample("release-two-roots").join(WORKFLOW), "stale\n")?;
    let before = tree(&root.0)?;
    let output = bless(&root, &[])?;
    assert_ne!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(tree(&root.0)?, before, "a stale sample file was rewritten");
    Ok(())
}

#[test]
fn update_shaped_variables_do_not_turn_a_compare_into_a_write() -> TestResult {
    let root = Root::with("inert", &["single-crate"])?;
    fs::write(root.sample("single-crate").join(WORKFLOW), "stale\n")?;
    let before = tree(&root.0)?;
    let output = Command::new(std::env::current_exe()?)
        .args(["--exact", GOLDEN_TEST])
        .env_remove("CI")
        .env_remove("GITHUB_ACTIONS")
        .env("VELNOR_GOLDEN_SAMPLES_ROOT", root.samples())
        .env("UPDATE_GOLDENS", "1")
        .env("UPDATE_TRUST_SNAPSHOTS", "1")
        .env("VELNOR_UPDATE_GOLDENS", "1")
        .output()?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains(GOLDEN_TEST), "the child ran no test\n{stdout}");
    assert!(!output.status.success(), "the stale golden was accepted\n{stdout}");
    assert_eq!(tree(&root.0)?, before, "the compare rewrote a file");
    Ok(())
}

fn run_in(directory: &Path, root: &Path) -> Result<Output, Box<dyn std::error::Error>> {
    Ok(Command::new(env!("CARGO_BIN_EXE_velnor-gen"))
        .current_dir(directory)
        .arg("--root")
        .arg(root)
        .arg("bless")
        .env_remove("CI")
        .env_remove("GITHUB_ACTIONS")
        .output()?)
}

#[test]
fn a_relative_root_without_samples_does_not_reach_the_samples_of_the_current_directory() -> TestResult {
    let root = Root::with("relative", &["single-crate"])?;
    fs::write(root.sample("single-crate").join(WORKFLOW), "stale\n")?;
    let before = tree(&root.0)?;
    let output = run_in(&root.0, Path::new("elsewhere"))?;
    assert_eq!(output.status.code(), Some(2), "the samples above a relative --root were blessed: {}", stderr(&output));
    assert!(stderr(&output).contains("elsewhere"), "the refusal does not name the root: {}", stderr(&output));
    assert_eq!(tree(&root.0)?, before, "a sample outside --root was rewritten");
    Ok(())
}

#[test]
fn a_root_inside_a_checkout_does_not_reach_the_samples_of_its_ancestor() -> TestResult {
    let root = Root::with("nested", &["single-crate"])?;
    fs::write(root.sample("single-crate").join(WORKFLOW), "stale\n")?;
    let inner = root.0.join("subdirectory/deeper");
    fs::create_dir_all(&inner)?;
    let before = tree(&root.0)?;
    let output = run_in(&root.0, &inner)?;
    assert_eq!(output.status.code(), Some(2), "the samples of an ancestor were blessed: {}", stderr(&output));
    assert_eq!(tree(&root.0)?, before, "a sample outside --root was rewritten");
    Ok(())
}

#[test]
fn a_root_that_contains_the_samples_is_blessed_from_any_working_directory() -> TestResult {
    let root = Root::with("explicit", &["single-crate"])?;
    fs::write(root.sample("single-crate").join(WORKFLOW), "stale\n")?;
    let elsewhere = std::env::temp_dir();
    let output = run_in(&elsewhere, &root.0)?;
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_ne!(fs::read_to_string(root.sample("single-crate").join(WORKFLOW))?, "stale\n");
    Ok(())
}

#[test]
fn a_write_failure_in_a_later_sample_leaves_every_sample_unchanged() -> TestResult {
    let root = Root::with("late-failure", &["single-crate", "release-bin"])?;
    fs::write(root.sample("release-bin/expected/.github/workflows/release.yml"), "stale\n")?;
    fs::write(root.sample("single-crate").join(WORKFLOW), "stale\n")?;
    let blocker = root.sample("single-crate/expected/.github/workflows/.ci.yml.velnor-gen");
    fs::create_dir_all(&blocker)?;
    fs::write(blocker.join("keep"), "a directory sits where the temporary file of ci.yml goes\n")?;
    let before = tree(&root.0)?;
    let output = bless(&root, &[])?;
    assert_eq!(output.status.code(), Some(2), "{}", stderr(&output));
    assert!(stderr(&output).contains(".ci.yml.velnor-gen"), "the write did not fail on the blocked temporary file: {}", stderr(&output));
    assert_eq!(tree(&root.0)?, before, "release-bin sorts before single-crate and was rewritten before the failure");
    Ok(())
}

#[test]
fn a_directory_at_the_destination_of_a_later_sample_leaves_every_sample_unchanged() -> TestResult {
    let root = Root::with("late-directory", &["single-crate", "release-bin"])?;
    fs::write(root.sample("release-bin/expected/.github/workflows/release.yml"), "stale\n")?;
    let destination = root.sample("single-crate").join(WORKFLOW);
    fs::remove_file(&destination)?;
    fs::create_dir_all(&destination)?;
    fs::write(destination.join("keep"), "a directory sits where ci.yml goes\n")?;
    let before = tree(&root.0)?;
    let output = bless(&root, &[])?;
    assert_eq!(output.status.code(), Some(2), "{}", stderr(&output));
    assert!(stderr(&output).contains("ci.yml is not a regular file"), "{}", stderr(&output));
    assert_eq!(tree(&root.0)?, before, "release-bin sorts before single-crate and was rewritten before the failure");
    Ok(())
}
