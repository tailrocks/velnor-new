// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[path = "configuration_audit/unrebuilt_profile.rs"]
mod unrebuilt_profile;

#[test]
fn audit_ignores_dep_info_of_an_invalidated_unrebuilt_configuration() {
    let mut fixture = configuration_fixture();
    let (_, alt_dep_info) = cache_both_configurations(&fixture);
    let paths = format!("{}", alt_dep_info.display());
    stage_and_apply_cli_change(&mut fixture, &paths);
    let first_audit = fixture
        .helper_with_env(&["inputs", "audit"], "MBX_SHARE_OUT_DIR", "0")
        .0;
    assert!(
        first_audit.status.success(),
        "{}",
        String::from_utf8_lossy(&first_audit.stderr)
    );
    let saved = fixture
        .helper_with_env(&["inputs", "save"], "MBX_SHARE_OUT_DIR", "0")
        .0;
    assert!(
        saved.status.success(),
        "{}",
        String::from_utf8_lossy(&saved.stderr)
    );
    let alt_fingerprint = unit_fingerprint(&alt_dep_info);
    let unit = alt_fingerprint.parent().unwrap_or_else(|| unreachable!());
    assert!(!unit.exists(), "{}", unit.display());
    assert!(
        !fixture
            .directory
            .join("target/.velnor-invalidated-units")
            .exists()
    );
    fixture.delta("stage");
    fs::remove_dir_all(fixture.directory.join("target")).unwrap_or_else(|e| unreachable!("{e}"));
    fixture.delta("apply");
    for arguments in [
        &["clippy", "--workspace", "--all-targets", "--offline"][..],
        &["build", "--workspace", "--all-targets", "--offline"][..],
    ] {
        success(&fixture.build_with(arguments));
    }
    let second_audit = fixture
        .helper_with_env(&["inputs", "audit"], "MBX_SHARE_OUT_DIR", "0")
        .0;
    assert!(
        second_audit.status.success(),
        "{}",
        String::from_utf8_lossy(&second_audit.stderr)
    );
}

#[test]
fn audit_refuses_dep_info_outside_the_invalidation_receipt() {
    let mut fixture = configuration_fixture();
    let (first_dep_info, second_dep_info) = cache_both_configurations(&fixture);
    let paths = format!(
        "{}, {}",
        first_dep_info.display(),
        second_dep_info.display()
    );
    stage_and_apply_cli_change(&mut fixture, &paths);
    let hash = "f00dbabe12345678";
    let orphan = fixture
        .directory
        .join(format!("target/debug/build/app/{hash}/out/x-{hash}.d"));
    fs::create_dir_all(orphan.parent().unwrap_or_else(|| unreachable!()))
        .unwrap_or_else(|error| unreachable!("{error}"));
    fs::write(&orphan, "").unwrap_or_else(|error| unreachable!("{error}"));
    let output = fixture
        .helper_with_env(&["inputs", "audit"], "MBX_SHARE_OUT_DIR", "0")
        .0;
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success(),
        "{stderr}; orphan: {}",
        orphan.display()
    );
    assert!(
        stderr.contains(&format!(
            "{} belongs to a unit with no fingerprint, so no build-script run can be matched to it",
            orphan.display()
        )),
        "{stderr}; orphan: {}",
        orphan.display()
    );
}

#[test]
fn audit_accepts_after_each_cached_configuration_is_rebuilt() {
    let (output, dep_info, dep_info_after_audit, fingerprint_after_audit, paths) =
        configuration_audit(true);
    assert!(
        output.status.success(),
        "{}; JSON dep-info paths: {paths}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        dep_info_after_audit,
        "rebuilt dep-info is missing: {dep_info:?}; JSON dep-info paths: {paths}"
    );
    assert!(
        fingerprint_after_audit,
        "rebuilt sibling fingerprint directory is missing for {dep_info:?}; JSON dep-info paths: {paths}"
    );
    let mut fixture = configuration_fixture();
    let (_, alt_dep_info) = cache_both_configurations(&fixture);
    stage_and_apply_cli_change(&mut fixture, &alt_dep_info.display().to_string());
    rebuild_alt(&fixture);
    let saved = fixture
        .helper_with_env(&["inputs", "save"], "MBX_SHARE_OUT_DIR", "0")
        .0;
    assert!(
        saved.status.success(),
        "{}",
        String::from_utf8_lossy(&saved.stderr)
    );
    assert!(
        unit_fingerprint(&alt_dep_info)
            .parent()
            .is_some_and(Path::exists)
    );
}
