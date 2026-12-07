// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{audit, own_units, unit, workspace_below_the_root};

const TARGET: &str = "rust/target";
const NESTED_ROOT: &str = "rust/target/tests/trybuild/demo/target";
const DEP_INFO: &str = "debug/deps/trybuild000-f00000000000000d.d";
const UNMATCHED: &str = "unit with no fingerprint";

#[test]
fn nested_test_cargo_target_root_is_reported_as_foreign() {
    let repo = workspace_below_the_root();
    own_units(&repo, "rust/target/debug", &[]);
    unit(&repo, &format!("{NESTED_ROOT}/CACHEDIR.TAG"), "");
    unit(&repo, &format!("{NESTED_ROOT}/.rustc_info.json"), "{}");
    unit(&repo, &format!("{NESTED_ROOT}/{DEP_INFO}"), "out.d: source.rs\n");

    let output = audit(&repo, &["--write"]);
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("foreign nested Cargo target roots"), "{stdout}");
    assert!(stdout.contains(NESTED_ROOT), "{stdout}");
}

#[test]
fn an_unmatched_dep_info_in_the_audited_target_still_fails() {
    let repo = workspace_below_the_root();
    own_units(&repo, "rust/target/debug", &[]);
    unit(
        &repo,
        &format!("{TARGET}/debug/deps/trybuild000-f00000000000000d.d"),
        "out.d: source.rs\n",
    );

    let output = audit(&repo, &["--write"]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains(UNMATCHED),
        "{output:?}"
    );
}

#[test]
fn a_nested_directory_without_target_root_markers_is_still_audited() {
    let repo = workspace_below_the_root();
    own_units(&repo, "rust/target/debug", &[]);
    unit(&repo, &format!("{NESTED_ROOT}/{DEP_INFO}"), "out.d: source.rs\n");

    let output = audit(&repo, &["--write"]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains(UNMATCHED),
        "{output:?}"
    );
}

#[test]
fn planted_markers_in_the_audited_profile_dir_do_not_exempt_its_output() {
    let repo = workspace_below_the_root();
    own_units(&repo, "rust/target/debug", &[]);
    unit(&repo, "rust/target/debug/CACHEDIR.TAG", "");
    unit(&repo, "rust/target/debug/.rustc_info.json", "{}");
    unit(
        &repo,
        "rust/target/debug/deps/trybuild000-f00000000000000d.d",
        "out.d: source.rs\n",
    );

    let output = audit(&repo, &["--write"]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains(UNMATCHED),
        "{output:?}"
    );
}

#[test]
fn planted_markers_in_a_deps_dir_do_not_exempt_it() {
    let repo = workspace_below_the_root();
    own_units(&repo, "rust/target/debug", &[]);
    unit(&repo, "rust/target/debug/deps/CACHEDIR.TAG", "");
    unit(&repo, "rust/target/debug/deps/.rustc_info.json", "{}");
    unit(
        &repo,
        "rust/target/debug/deps/trybuild000-f00000000000000d.d",
        "out.d: source.rs\n",
    );

    let output = audit(&repo, &["--write"]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains(UNMATCHED),
        "{output:?}"
    );
}
