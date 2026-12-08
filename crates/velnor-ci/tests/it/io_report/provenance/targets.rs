// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{Repo, snapshot_file, witness_file};
use serde_json::json;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use velnor_ci::inputs::inputs_file;
use velnor_ci::report::LaneMetrics;
use velnor_ci::telemetry::INVOCATIONS;

type ResultTest = Result<(), Box<dyn std::error::Error>>;
const HIT: &str = r#"{"restore":{"outcome":"success","outputs":{"cache-primary-key":"key","cache-matched-key":"key","cache-hit":"true"}}}"#;
const NESTED_ROOT: &str = "crates/termrock/tests/consumers/keyed-modal";
const NESTED_TARGET: &str = "target/velnor-roots/crates_termrock_tests_consumers_keyed_modal";
const NESTED_TARGET_RELATIVE: &str =
    "../../../../../target/velnor-roots/crates_termrock_tests_consumers_keyed_modal";

fn fixture(root: &str) -> Result<Repo, Box<dyn std::error::Error>> {
    let repo = Repo::new("report-configured-target");
    let path = |name: &str| format!("{root}{name}");
    repo.write_all(&[
        (".gitignore", "/target/\n/cache-output/\n/nested/target/\n"),
        (
            &path("Cargo.toml"),
            "[package]\nname='demo'\nversion='0.1.0'\nedition='2024'\n",
        ),
        (&path("src/lib.rs"), "pub fn value() {}\n"),
        (
            &path("Cargo.lock"),
            "version=4\n[[package]]\nname='demo'\nversion='0.1.0'\n",
        ),
        ("sibling.txt", "outside Cargo root\n"),
    ]);
    let target = if root.is_empty() {
        "cache-output"
    } else {
        "../cache-output"
    };
    repo.write(
        &path(".cargo/config.toml"),
        &format!("[build]\ntarget-dir='{target}'\n"),
    );
    super::super::metadata_inputs(&repo)?;
    velnor_gen::io::write_metadata(repo.root())?;
    Ok(repo)
}

fn inputs(repo: &Repo, root: &str, action: &str) -> ResultTest {
    let target = if root.is_empty() {
        "cache-output"
    } else {
        "../cache-output"
    };
    let output = Command::new(env!("CARGO_BIN_EXE_velnor-ci"))
        .args(["inputs", action, "--target-dir", target])
        .current_dir(repo.root().join(root))
        .output()?;
    assert!(output.status.success(), "{output:?}");
    Ok(())
}

fn report(repo: &Repo, root: &str, steps: &str) -> Result<LaneMetrics, Box<dyn std::error::Error>> {
    report_target(repo, root, steps, None)
}

fn report_target(
    repo: &Repo,
    root: &str,
    steps: &str,
    target: Option<&Path>,
) -> Result<LaneMetrics, Box<dyn std::error::Error>> {
    let directory = fs::canonicalize(repo.root().join(root))?;
    let mut invocation = crate::report::lane()["invocations"][0].clone();
    invocation["argv"] = json!(["cargo", "check"]);
    invocation["root"] = json!(directory);
    invocation["compilations"] = json!([]);
    invocation["target_directory"] = json!(target);
    invocation["progress"] = json!([
        {"kind":"Compiling","package":"dependency","version":"1.0.0","location":null},
        {"kind":"Checking","package":"demo","version":"0.1.0","location":directory}
    ]);
    fs::write(repo.root().join(INVOCATIONS), format!("{invocation}\n"))?;
    let root = if root.is_empty() {
        "."
    } else {
        root.trim_end_matches('/')
    };
    let cache =
        json!([{"family":"target","root":root,"restore_step":"restore","save_step":"save"}]);
    super::super::report(repo, &cache, steps)
}

fn nested_repository_input() -> Result<(Repo, PathBuf, PathBuf, Repo), Box<dyn std::error::Error>> {
    let repo = fixture(&format!("{NESTED_ROOT}/"))?;
    repo.write(
        &format!("{NESTED_ROOT}/.cargo/config.toml"),
        &format!("[build]\ntarget-dir='../../../../../{NESTED_TARGET}'\n"),
    );
    repo.write("root-input.txt", "repository input before restore\n");
    repo.write(
        &format!("{NESTED_ROOT}/listed-input.txt"),
        "listed nested input\n",
    );
    repo.write(
        ".velnor/rust-inputs.lock",
        &format!("{NESTED_ROOT}/listed-input.txt\tdemo\n"),
    );
    repo.write(
        &format!("{NESTED_ROOT}/src/lib.rs"),
        "pub const INPUT: &str = include_str!(\"../../../../../../root-input.txt\");\n",
    );
    velnor_gen::io::write_metadata(repo.root())?;
    repo.git(&["add", "--all"]);
    repo.commit();
    let root = repo.root().join(NESTED_ROOT);
    let target = repo.root().join(NESTED_TARGET);
    let cache_repo = Repo::empty("nested-input-scope-cache");
    let cache = cache_repo.root().join("velnor-input-scopes-rust.json");
    let saved = Command::new(env!("CARGO_BIN_EXE_velnor-ci"))
        .args(["inputs", "save", "--target-dir", NESTED_TARGET_RELATIVE])
        .current_dir(&root)
        .env("GITHUB_JOB", "rust")
        .output()?;
    assert!(saved.status.success(), "{saved:?}");
    restore_nested(&repo, &root, &target, &cache)?;
    assert!(
        target
            .join(witness_file(&format!("{NESTED_ROOT}/")))
            .is_file()
    );
    Ok((repo, root, cache, cache_repo))
}

fn restore_nested(repo: &Repo, root: &Path, target: &Path, cache: &Path) -> ResultTest {
    let restored = Command::new(env!("CARGO_BIN_EXE_velnor-ci"))
        .args(["inputs", "restore-all", "--root-target"])
        .arg(root)
        .arg(target)
        .args(["--scope-cache"])
        .arg(cache)
        .current_dir(repo.root())
        .env("GITHUB_JOB", "rust")
        .output()?;
    assert!(restored.status.success(), "{restored:?}");
    Ok(())
}

fn run_nested_cargo(repo: &Repo, root: &Path, target: &Path) -> ResultTest {
    let script = repo.root().join("cargo-fixture");
    fs::write(
        &script,
        "#!/bin/sh\nprintf '   Compiling dependency v1.0.0\\n' >&2\n",
    )?;
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755))?;
    let output = Command::new(env!("CARGO_BIN_EXE_velnor-ci"))
        .args(["run", "--"])
        .arg(script)
        .current_dir(root)
        .env("RUNNER_TEMP", repo.root())
        .env("CARGO_TARGET_DIR", target)
        .output()?;
    assert!(output.status.success(), "{output:?}");
    Ok(())
}

fn nested_report(repo: &Repo) -> Result<LaneMetrics, Box<dyn std::error::Error>> {
    let cache = json!([{
        "family":"target",
        "root":NESTED_ROOT,
        "restore_step":"restore",
        "save_step":"save"
    }]);
    super::super::report(repo, &cache, HIT)
}

#[test]
fn nested_repository_compile_input_matches_restore_and_save_scope() -> ResultTest {
    let (repo, root, scope_cache, _scope_cache_repo) = nested_repository_input()?;
    let target = repo.root().join(NESTED_TARGET);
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
    let witness = fs::read_to_string(target.join(witness_file(&format!("{NESTED_ROOT}/"))))?;
    assert!(witness.contains("root-input.txt\t"), "{witness}");
    let metrics = nested_report(&repo)?;
    assert!(metrics.verification_errors.is_empty(), "{metrics:?}");
    fs::remove_file(target.join(witness_file(&format!("{NESTED_ROOT}/"))))?;
    let metrics = nested_report(&repo)?;
    assert!(
        metrics
            .verification_errors
            .iter()
            .any(|line| line.contains("witness is missing or changed")),
        "{metrics:?}"
    );
    Ok(())
}

#[test]
fn nested_repository_compile_input_change_after_restore_is_reported() -> ResultTest {
    let (repo, root, _, _scope_cache_repo) = nested_repository_input()?;
    run_nested_cargo(&repo, &root, &repo.root().join(NESTED_TARGET))?;
    repo.write("root-input.txt", "repository input changed after restore\n");
    let metrics = nested_report(&repo)?;
    assert!(
        metrics
            .verification_errors
            .iter()
            .any(|line| line.contains("witness is missing or changed")),
        "{metrics:?}"
    );
    Ok(())
}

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
    assert!(saved.status.success(), "{saved:?}");
    let metrics = nested_report(&repo)?;
    assert!(
        metrics
            .verification_errors
            .iter()
            .any(|line| line.contains("witness is missing or changed")),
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

#[test]
fn restored_target_warmth_is_scoped_to_each_invocations_effective_target() -> ResultTest {
    let repo = fixture("")?;
    inputs(&repo, "", "save")?;
    inputs(&repo, "", "restore")?;
    let target = fs::canonicalize(repo.root())?.join("cache-output");
    let override_target = repo.root().join("other-target");
    for (actual, warm) in [
        (None, true),
        (Some(target.as_path()), true),
        (Some(override_target.as_path()), false),
    ] {
        let metrics = report_target(&repo, "", HIT, actual)?;
        assert_eq!(metrics.invocations[0].compilations.len(), 2);
        assert_eq!(metrics.invocations[0].restored_target_usable, Some(warm));
        assert_eq!(metrics.violations.len(), usize::from(warm), "{metrics:?}");
        assert!(metrics.verification_errors.is_empty(), "{metrics:?}");
    }
    Ok(())
}

#[test]
fn configured_target_warm_report_ignores_default_target_decoy() -> ResultTest {
    let repo = fixture("")?;
    inputs(&repo, "", "save")?;
    inputs(&repo, "", "restore")?;
    fs::create_dir_all(repo.root().join("target/.velnor"))?;
    fs::write(
        repo.root().join("target").join(snapshot_file("")),
        "malformed\n",
    )?;
    fs::write(repo.root().join("target").join(witness_file("")), "stale\n")?;
    let metrics = report(&repo, "", HIT)?;
    assert!(metrics.caches[0].usable, "{metrics:?}");
    assert!(metrics.caches[0].usable_same_lock, "{metrics:?}");
    assert!(metrics.verification_errors.is_empty(), "{metrics:?}");
    assert!(
        metrics
            .violations
            .iter()
            .any(|line| line.contains("demo v0.1.0")),
        "{metrics:?}"
    );
    assert!(
        !metrics
            .violations
            .iter()
            .any(|line| line.contains("dependency v1.0.0")),
        "{metrics:?}"
    );
    assert_eq!(metrics.invocations[0].target_directory, None);
    Ok(())
}

#[test]
fn configured_target_restore_miss_rejects_stale_snapshot() -> ResultTest {
    let repo = fixture("")?;
    inputs(&repo, "", "save")?;
    inputs(&repo, "", "restore")?;
    let target = repo.root().join("cache-output");
    assert!(target.join(snapshot_file("")).is_file());
    let metrics = report(
        &repo,
        "",
        r#"{"restore":{"outcome":"skipped","outputs":{}}}"#,
    )?;
    assert!(!metrics.caches[0].usable, "{metrics:?}");
    assert!(!metrics.caches[0].usable_same_lock, "{metrics:?}");
    assert!(metrics.violations.is_empty(), "{metrics:?}");
    fs::remove_file(target.join(inputs_file("")))?;
    inputs(&repo, "", "restore")?;
    assert!(!target.join(snapshot_file("")).exists());
    assert!(!target.join(witness_file("")).exists());
    let metrics = report(&repo, "", HIT)?;
    assert!(!metrics.caches[0].usable, "{metrics:?}");
    assert!(metrics.violations.is_empty(), "{metrics:?}");
    Ok(())
}

#[test]
fn nested_configured_target_keeps_root_scope_and_pre_cargo_witness() -> ResultTest {
    let repo = fixture("nested/")?;
    inputs(&repo, "nested/", "save")?;
    inputs(&repo, "nested/", "restore")?;
    let target = repo.root().join("cache-output");
    let snapshot = fs::read(target.join(snapshot_file("nested/")))?;
    let witness = fs::read(target.join(witness_file("nested/")))?;
    repo.write("sibling.txt", "outside root changed during Cargo\n");
    let metrics = report(&repo, "nested/", HIT)?;
    assert_eq!(metrics.invocations[0].root, "nested");
    assert!(metrics.caches[0].usable_same_lock, "{metrics:?}");
    assert!(metrics.verification_errors.is_empty(), "{metrics:?}");
    assert!(
        metrics.invocations[0]
            .compilations
            .iter()
            .any(|unit| unit.workspace && unit.unchanged),
        "{metrics:?}"
    );
    repo.write("nested/src/lib.rs", "pub fn changed_during_cargo() {}\n");
    inputs(&repo, "nested/", "save")?;
    assert_eq!(fs::read(target.join(snapshot_file("nested/")))?, snapshot);
    assert_eq!(fs::read(target.join(witness_file("nested/")))?, witness);
    let metrics = report(&repo, "nested/", HIT)?;
    assert!(metrics.caches[0].usable_same_lock, "{metrics:?}");
    assert!(
        metrics
            .verification_errors
            .iter()
            .any(|line| line.contains("changed during Cargo")),
        "{metrics:?}"
    );
    assert!(
        !repo
            .root()
            .join("nested/target")
            .join(snapshot_file("nested/"))
            .exists()
    );
    assert!(!Path::new(&metrics.invocations[0].root).is_absolute());
    Ok(())
}

#[test]
fn cli_target_override_keeps_compile_counts_on_a_cold_target() -> ResultTest {
    recorded_override(true)
}

#[test]
fn environment_target_override_keeps_compile_counts_on_a_cold_target() -> ResultTest {
    recorded_override(false)
}

fn recorded_override(cli: bool) -> ResultTest {
    let repo = fixture("")?;
    let script = repo.root().join("cargo-fixture");
    fs::write(
        &script,
        "#!/bin/sh\nprintf '   Compiling dependency v1.0.0\\n' >&2\n",
    )?;
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755))?;
    repo.git(&["add", "."]);
    inputs(&repo, "", "save")?;
    inputs(&repo, "", "restore")?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_velnor-ci"));
    command
        .args(["run", "--"])
        .arg(script)
        .current_dir(repo.root())
        .env("RUNNER_TEMP", repo.root())
        .env_remove("CARGO_TARGET_DIR");
    if cli {
        command.args(["--target-dir", "other-output"]);
    } else {
        command.env("CARGO_TARGET_DIR", "other-output");
    }
    assert!(command.output()?.status.success());
    let cache = json!([{"family":"target","root":".","restore_step":"restore","save_step":"save"}]);
    let metrics = super::super::report(&repo, &cache, HIT)?;
    assert!(metrics.caches[0].usable_same_lock, "{metrics:?}");
    assert_eq!(metrics.invocations[0].restored_target_usable, Some(false));
    assert_eq!(metrics.invocations[0].compilations.len(), 1);
    assert!(metrics.violations.is_empty(), "{metrics:?}");
    assert!(metrics.verification_errors.is_empty(), "{metrics:?}");
    Ok(())
}
