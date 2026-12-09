// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::*;

fn changed_source_is_checked(empty: bool) {
    let fixture = Fixture::new("delta-watchsets", false);
    fixture.incomplete_watchsets(empty);
    fixture.restore();
    assert_units(
        &fixture.build(),
        &[],
        &["app", "peer", "spare", "local", "stable"],
    );
    fixture
        .repo
        .write_unstaged("velnor-run.log", "Compiling app v0.1.0\n");
    success(&fixture.helper(&["inputs", "save"]).0);
    fixture.delta("stage");
    fixture.change(
        "app/src/lib.rs",
        "compile_error!(\"current source rejected\");\n",
    );
    fixture.restore();
    let output = fixture.build();
    fs::remove_dir_all(fixture.directory.join("target")).unwrap_or_else(|e| unreachable!("{e}"));
    let cold = fixture.build();
    assert!(!cold.status.success(), "{cold:?}");
    assert!(String::from_utf8_lossy(&cold.stderr).contains("current source rejected"));
    assert!(
        !output.status.success(),
        "changed source was reused: {output:?}"
    );
    assert!(String::from_utf8_lossy(&output.stderr).contains("current source rejected"));
}

#[test]
fn changed_source_is_checked_despite_empty_cached_watchsets() {
    changed_source_is_checked(true);
}

#[test]
fn changed_source_is_checked_despite_nonempty_incomplete_cached_watchsets() {
    changed_source_is_checked(false);
}

#[test]
fn a_changed_member_rechecks_its_dependents_and_every_unlisted_path_package() {
    let fixture = Fixture::new("delta-selective-members", false);
    fixture.incomplete_watchsets(false);
    fixture.change("app/src/lib.rs", "pub fn value() -> u32 { 3 }\n");
    fixture.restore();
    assert_units(
        &fixture.build(),
        &["app", "peer", "local", "stable"],
        &["spare"],
    );
}

#[test]
fn changed_local_dependency_rechecks_every_cached_package() {
    let fixture = Fixture::new("delta-selective-local", false);
    fixture.incomplete_watchsets(false);
    fixture.change("local/src/lib.rs", "pub fn value() -> u32 { 4 }\n");
    fixture.restore();
    assert_units(
        &fixture.build(),
        &["app", "peer", "spare", "local", "stable"],
        &[],
    );
}

#[test]
fn repository_root_apply_rechecks_the_nested_target_workspace() {
    let fixture = Fixture::new("delta-nested-target", true);
    fixture.incomplete_watchsets(false);
    fixture.change(
        "app/src/lib.rs",
        "compile_error!(\"nested current source rejected\");\n",
    );
    fixture.restore();
    let output = fixture.build();
    fs::remove_dir_all(fixture.directory.join("target")).unwrap_or_else(|e| unreachable!("{e}"));
    let cold = fixture.build();
    assert!(!cold.status.success(), "{cold:?}");
    assert!(String::from_utf8_lossy(&cold.stderr).contains("nested current source rejected"));
    assert!(
        !output.status.success(),
        "nested source was reused: {output:?}"
    );
    let log = String::from_utf8_lossy(&output.stderr);
    assert!(log.contains("nested current source rejected"), "{log}");
}

#[test]
fn nested_workspace_parent_configuration_cannot_keep_old_fingerprints() {
    let fixture = Fixture::new("delta-parent-configuration", true);
    fixture.incomplete_watchsets(false);
    fixture.change("../.cargo/config.toml", "[build]\njobs=1\n");
    fixture.restore();
    assert_units(
        &fixture.build(),
        &["app", "peer", "spare", "local", "stable"],
        &[],
    );
}

fn shared_local_source_is_checked(custom_target: bool) {
    let mut fixture = Fixture::unbuilt("delta-custom-local-target", false);
    if custom_target {
        fixture.repo.write(
            "local/Cargo.toml",
            "[package]\nname='local'\nversion='0.1.0'\nedition='2024'\n[lib]\npath='../app/src/shared.rs'\n",
        );
    } else {
        fixture.repo.write(
            "local/src/lib.rs",
            "#[path=\"../../app/src/shared.rs\"]\nmod shared;\npub fn value() -> u32 { shared::value() }\n",
        );
    }
    fixture
        .repo
        .write("app/src/shared.rs", "pub fn value() -> u32 { 1 }\n");
    fixture.build_baseline(false);
    let artifact = fixture.directory.join("target/debug/libspare.rlib");
    let compiled = fs::read(&artifact).unwrap_or_else(|e| unreachable!("{e}"));
    fixture.incomplete_watchsets(false);
    fixture.restore();
    assert_units(
        &fixture.build(),
        &[],
        &["app", "peer", "spare", "local", "stable"],
    );
    fixture
        .repo
        .write_unstaged("velnor-run.log", "Compiling app v0.1.0\n");
    success(&fixture.helper(&["inputs", "save"]).0);
    fixture.delta("stage");
    fixture.change(
        "app/src/shared.rs",
        "compile_error!(\"custom local source rejected\");\n",
    );
    fixture.restore();
    assert_eq!(
        fs::read(&artifact).unwrap_or_else(|e| unreachable!("{e}")),
        compiled
    );
    let restored = fixture.build();
    fs::remove_dir_all(fixture.directory.join("target")).unwrap_or_else(|e| unreachable!("{e}"));
    let cold = fixture.build();
    assert!(!cold.status.success(), "{cold:?}");
    assert!(String::from_utf8_lossy(&cold.stderr).contains("custom local source rejected"));
    assert!(
        !restored.status.success(),
        "custom local source was reused: {restored:?}"
    );
    assert!(String::from_utf8_lossy(&restored.stderr).contains("custom local source rejected"));
}

#[test]
fn custom_local_target_inside_a_member_cannot_reuse_rejected_source() {
    shared_local_source_is_checked(true);
}

#[test]
fn local_module_inside_a_member_cannot_reuse_rejected_source() {
    shared_local_source_is_checked(false);
}
