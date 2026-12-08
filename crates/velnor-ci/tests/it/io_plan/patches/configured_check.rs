use super::fixtures::{nested_patch_configurations_repo, patch_configurations_repo};
use super::{root_selections, stale_plan_command};

#[test]
fn patch_placement_preserves_another_roots_configured_check_trigger() {
    let repo = patch_configurations_repo("patch-check-configurations");
    let output = stale_plan_command(&repo)
        .args([
            "plan",
            "--explain",
            "--changed",
            "tools/vendor/patched/checks.json",
        ])
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        root_selections(&output),
        "Cargo.toml: all:unknown-path:tools/vendor/patched/checks.json\ntools/Cargo.toml: all:unknown-path:tools/vendor/patched/checks.json\ntools/vendor/patched/Cargo.toml: all:unknown-path:tools/vendor/patched/checks.json\n"
    );
}

#[test]
fn nested_patch_root_preserves_another_roots_configured_check_trigger() {
    let repo = nested_patch_configurations_repo("nested-patch-check-configurations");
    let output = stale_plan_command(&repo)
        .args([
            "plan",
            "--explain",
            "--changed",
            "tools/vendor/patched/checks.json",
        ])
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        root_selections(&output),
        "Cargo.toml: all:unknown-path:tools/vendor/patched/checks.json\ntools/Cargo.toml: all:unknown-path:tools/vendor/patched/checks.json\ntools/vendor/patched/nested/Cargo.toml: all:unknown-path:tools/vendor/patched/checks.json\n"
    );
}
