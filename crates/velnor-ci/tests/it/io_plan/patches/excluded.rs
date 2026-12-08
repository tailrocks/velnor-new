use super::fixtures::{direct_excluded_patch_repo, transitive_excluded_patch_repo};
use super::{root_selections, stale_plan_command};

#[test]
fn source_in_an_excluded_transitive_patch_preserves_unknown_path_selection() {
    let repo = transitive_excluded_patch_repo("transitive-patch-source");
    let output = stale_plan_command(&repo)
        .args([
            "plan",
            "--explain",
            "--changed",
            "vendor/patched/src/lib.rs",
        ])
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        root_selections(&output),
        "Cargo.toml: all:unknown-path:vendor/patched/src/lib.rs\nindependent/Cargo.toml: all:unknown-path:vendor/patched/src/lib.rs\n"
    );
}

#[test]
fn unaccounted_readme_in_an_excluded_direct_patch_preserves_unknown_selection() {
    let repo = direct_excluded_patch_repo("direct-patch-readme");
    let output = stale_plan_command(&repo)
        .args(["plan", "--explain", "--changed", "vendor/patched/README.md"])
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        root_selections(&output),
        "Cargo.toml: all:unknown-path:vendor/patched/README.md\nindependent/Cargo.toml: all:unknown-path:vendor/patched/README.md\n"
    );
}
