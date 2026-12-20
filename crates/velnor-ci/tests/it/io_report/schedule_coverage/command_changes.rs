// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::*;
use std::os::unix::fs::PermissionsExt;

fn assert_changed_demo_command(replayed: &Invocation, producer: &Invocation) {
    let old_units = hashes(producer, "demo");
    let new_units = hashes(replayed, "demo");
    assert_ne!(replayed.argv, producer.argv);
    assert_eq!(replayed.execution, producer.execution);
    assert!(!old_units.is_empty() && !new_units.is_empty());
    assert!(old_units.is_disjoint(&new_units));
}

#[test]
fn a_changed_cargo_home_config_leaves_the_expanded_command_strict() -> ResultTest {
    let repo = partial_cache()?;
    let producer = captured(&repo)?;
    restore(&repo, "schedule", "3")?;
    fs::write(
        repo.root().join("cargo-home/config.toml"),
        "[profile.dev]\nopt-level = 1\n",
    )?;
    cargo_check(&repo, "schedule", "3", &["--workspace"])?;
    assert_changed_demo_command(&captured(&repo)?, &producer);
    assert_waste(&report_schedule(&repo, "schedule", "3", "2")?, "demo");
    Ok(())
}

#[test]
fn a_cargo_build_rustflags_override_leaves_the_expanded_command_strict() -> ResultTest {
    let repo = partial_cache()?;
    let producer = captured(&repo)?;
    restore(&repo, "schedule", "3")?;
    cargo_check_with_setting(
        &repo,
        "schedule",
        "3",
        &["--workspace"],
        Some(("CARGO_BUILD_RUSTFLAGS", "--cfg graph_changed")),
    )?;
    assert_changed_demo_command(&captured(&repo)?, &producer);
    assert_waste(&report_schedule(&repo, "schedule", "3", "2")?, "demo");
    Ok(())
}

#[test]
fn a_cargo_home_config_change_during_the_command_leaves_the_report_strict() -> ResultTest {
    let repo = partial_cache()?;
    restore(&repo, "schedule", "3")?;
    let cargo = repo.root().join("cargo");
    fs::write(
        &cargo,
        "#!/bin/sh\nset -eu\n\"$REAL_CARGO\" \"$@\"\nprintf '[profile.dev]\\nopt-level = 1\\n' > \"$CARGO_HOME/config.toml\"\n",
    )?;
    fs::set_permissions(&cargo, fs::Permissions::from_mode(0o755))?;
    let mut process = command(&repo, "schedule", "3");
    process.env("REAL_CARGO", toolchain_binary("cargo")?);
    prepare_cargo_check(
        &repo,
        &mut process,
        cargo.to_str().ok_or("cargo path")?,
        &["--workspace"],
    )?;
    succeed(&mut process)?;

    assert_waste(&report_schedule(&repo, "schedule", "3", "2")?, "other");
    Ok(())
}

#[test]
fn rustdoc_only_inline_flags_preserve_evidence_of_new_library_units() -> ResultTest {
    let repo = fixture_workspace()?;
    repo.write_all(&[
        ("Cargo.toml", "[package]\nname='demo'\nversion='0.1.0'\nedition='2024'\n[workspace]\nmembers=['other','extra']\nresolver='2'\n"),
        ("other/Cargo.toml", "[package]\nname='other'\nversion='0.1.0'\nedition='2024'\n[dependencies]\nextra={path='../extra'}\n"),
        ("extra/Cargo.toml", "[package]\nname='extra'\nversion='0.1.0'\nedition='2024'\n"),
        ("extra/src/lib.rs", "pub fn value() {}\n"),
        ("Cargo.lock", "version = 4\n[[package]]\nname='demo'\nversion='0.1.0'\n[[package]]\nname='extra'\nversion='0.1.0'\n[[package]]\nname='other'\nversion='0.1.0'\ndependencies=['extra']\n"),
    ]);
    commit_workspace(&repo)?;
    cargo_check(&repo, "push", "2", &["-p", "demo"])?;
    save(&repo, "push", "2")?;
    restore(&repo, "schedule", "3")?;
    let mut process = command(&repo, "schedule", "3");
    prepare_cargo(&repo, &mut process, &toolchain_binary("cargo")?)?;
    succeed(process.args([
        "doc",
        "--workspace",
        "--no-deps",
        "--locked",
        "--offline",
        "--message-format=json-render-diagnostics",
        "--config",
        "build.rustdocflags=[\"-D\",\"warnings\"]",
    ]))?;
    let recorded = captured(&repo)?;
    assert!(recorded.artifacts.iter().any(|artifact| {
        !artifact.fresh
            && artifact.filenames.iter().any(|file| {
                let path = std::path::Path::new(file);
                path.extension().is_some_and(|ext| ext == "rmeta")
                    && path
                        .file_stem()
                        .and_then(std::ffi::OsStr::to_str)
                        .is_some_and(|name| name.starts_with("libextra-"))
            })
    }));
    let metrics = report_schedule(&repo, "schedule", "3", "2")?;
    assert!(
        metrics
            .invocations
            .iter()
            .flat_map(|inv| &inv.compilations)
            .any(|event| event.package == "extra"
                && event.graph_coverage == velnor_ci::telemetry::GraphCoverage::NewUnit)
    );
    assert!(velnor_ci::report::check(&[metrics]).is_ok());
    Ok(())
}

#[test]
fn an_inline_profile_change_leaves_the_expanded_command_strict() -> ResultTest {
    let repo = partial_cache()?;
    let producer = captured(&repo)?;
    restore(&repo, "schedule", "3")?;
    cargo_check(
        &repo,
        "schedule",
        "3",
        &["--workspace", "--config", "profile.dev.opt-level=1"],
    )?;
    let consumer = captured(&repo)?;
    let previous = hashes(&producer, "demo");
    let current = hashes(&consumer, "demo");
    assert!(!previous.is_empty() && !current.is_empty());
    assert!(previous.is_disjoint(&current));
    assert_waste(&report_schedule(&repo, "schedule", "3", "2")?, "demo");
    Ok(())
}
