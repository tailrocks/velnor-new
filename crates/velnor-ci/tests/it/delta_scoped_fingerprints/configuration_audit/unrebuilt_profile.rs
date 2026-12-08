// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::*;

const CHANGED_LIBRARY: &str = "pub fn value() -> u32 { 3 }\n";

fn run_debug_build(fixture: &Fixture) {
    for arguments in [
        &["clippy", "--workspace", "--all-targets", "--offline"][..],
        &["build", "--workspace", "--all-targets", "--offline"][..],
        &["test", "--workspace", "--all-targets", "--offline"][..],
    ] {
        let output = fixture.run_build_with(arguments);
        assert!(
            output.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stderr),
            String::from_utf8_lossy(&output.stdout)
        );
    }
}

fn assert_audit_succeeds(fixture: &Fixture, phase: &str) {
    let output = fixture
        .helper_with_env(&["inputs", "audit"], "MBX_SHARE_OUT_DIR", "0")
        .0;
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "{phase}: {stderr}\n{}",
        String::from_utf8_lossy(&output.stdout)
    );
}

#[test]
fn an_unrebuilt_release_profile_saves_and_reuses_without_orphan_exports() {
    let mut fixture = configuration_fixture();
    for arguments in [
        &["build", "--workspace", "--all-targets", "--offline"][..],
        &[
            "build",
            "--workspace",
            "--all-targets",
            "--offline",
            "--release",
        ][..],
    ] {
        let output = fixture.run_build_with(arguments);
        assert!(
            output.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stderr),
            String::from_utf8_lossy(&output.stdout)
        );
    }
    let initial_save = fixture
        .helper_with_env(&["inputs", "save"], "MBX_SHARE_OUT_DIR", "0")
        .0;
    assert!(
        initial_save.status.success(),
        "{}",
        String::from_utf8_lossy(&initial_save.stderr)
    );
    fixture.delta("stage");
    fixture.change("src/lib.rs", CHANGED_LIBRARY);
    fixture.repo.git(&["add", "src/lib.rs"]);
    fixture.prepare();
    fixture.delta("apply");
    run_debug_build(&fixture);
    assert_audit_succeeds(&fixture, "before save");
    let release_exports = [
        fixture.directory.join("target/release/libapp.rlib"),
        fixture.directory.join("target/release/libapp.d"),
    ];
    assert!(release_exports.iter().all(|path| path.is_file()));
    let receipt = fixture.directory.join("target/.velnor-invalidated-units");
    let receipt_contents =
        fs::read_to_string(receipt).unwrap_or_else(|error| unreachable!("{error}"));
    let release_units: Vec<_> = receipt_contents
        .lines()
        .filter(|unit| unit.starts_with("release/build/app/"))
        .map(PathBuf::from)
        .collect();
    assert!(!release_units.is_empty(), "{receipt_contents}");

    let save = fixture
        .helper_with_env(&["inputs", "save"], "MBX_SHARE_OUT_DIR", "0")
        .0;
    assert!(
        save.status.success(),
        "{}",
        String::from_utf8_lossy(&save.stderr)
    );
    assert!(
        !fixture
            .directory
            .join("target/.velnor-invalidated-units")
            .exists()
    );
    assert!(
        release_units
            .iter()
            .all(|unit| !fixture.directory.join("target").join(unit).exists())
    );
    assert!(release_exports.iter().all(|path| !path.exists()));
    assert_audit_succeeds(&fixture, "after save");

    fixture.delta("stage");
    fs::remove_dir_all(fixture.directory.join("target"))
        .unwrap_or_else(|error| unreachable!("{error}"));
    fixture.prepare();
    fixture.delta("apply");
    run_debug_build(&fixture);
    assert_audit_succeeds(&fixture, "after fresh apply");
}
