// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;

use super::{audit, own_units, own_units_in, unit, workspace_below_the_root};

const DEBUG: &str = "rust/target/debug";
const NESTED_TARGET: &str = "rust/target/tests/trybuild";
const UNMATCHED: &str = "unit with no fingerprint";

fn markers(repo: &crate::io::Repo, directory: &str) {
    unit(repo, &format!("{directory}/CACHEDIR.TAG"), "");
    unit(repo, &format!("{directory}/.rustc_info.json"), "{}");
}

fn triple_markers(repo: &crate::io::Repo, directory: &str) {
    unit(repo, &format!("{directory}/CACHEDIR.TAG"), "");
}

fn declaration(repo: &crate::io::Repo, value: &str) {
    repo.write(
        ".velnor/rust-ci.toml",
        &format!("nested_target_dirs = [{value}]\n"),
    );
}

#[test]
fn a_declared_trybuild_root_with_its_own_debug_directory_is_reported_and_exempt() {
    let repo = workspace_below_the_root();
    own_units(&repo, DEBUG, &[]);
    declaration(&repo, "\"tests/trybuild\"");
    markers(&repo, NESTED_TARGET);
    unit(
        &repo,
        &format!("{NESTED_TARGET}/debug/deps/trybuild000-f00000000000000d.d"),
        "out.d: source.rs\n",
    );

    let output = audit(&repo, &["--write"]);
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("foreign nested Cargo target roots"),
        "{stdout}"
    );
    assert!(stdout.contains(NESTED_TARGET), "{stdout}");
}

#[test]
fn an_undeclared_marker_bearing_trybuild_target_is_audited() {
    let repo = workspace_below_the_root();
    own_units(&repo, DEBUG, &[]);
    markers(&repo, NESTED_TARGET);
    unit(
        &repo,
        &format!("{NESTED_TARGET}/debug/deps/trybuild000-f00000000000000d.d"),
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
fn a_declared_target_triple_cannot_hide_cross_target_output() {
    let target = "rust/target/x86_64-unknown-linux-gnu/debug";
    let output = format!("{target}/deps/cross000-f00000000000000d.d");
    let repo = workspace_below_the_root();
    unit(
        &repo,
        "rust-toolchain.toml",
        "[toolchain]\ntargets = [\"x86_64-unknown-linux-gnu\"]\n",
    );
    own_units(&repo, DEBUG, &[]);
    unit(&repo, &output, "out.d: source.rs\n");

    let audited = audit(&repo, &["--write"]);
    assert_eq!(audited.status.code(), Some(1), "{audited:?}");
    assert!(
        String::from_utf8_lossy(&audited.stderr).contains(UNMATCHED),
        "{audited:?}"
    );

    let repo = workspace_below_the_root();
    unit(
        &repo,
        "rust-toolchain.toml",
        "[toolchain]\ntargets = [\"x86_64-unknown-linux-gnu\"]\n",
    );
    own_units(&repo, DEBUG, &[]);
    triple_markers(&repo, "rust/target/x86_64-unknown-linux-gnu");
    unit(&repo, &output, "out.d: source.rs\n");
    declaration(&repo, "\"x86_64-unknown-linux-gnu\"");

    let rejected = audit(&repo, &["--write"]);
    assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
    assert!(
        String::from_utf8_lossy(&rejected.stderr).contains("not a Cargo target root"),
        "{rejected:?}"
    );
}

#[test]
fn a_declared_command_line_target_cannot_hide_cross_target_output() {
    let triple = "x86_64-unknown-linux-gnu";
    let target = format!("rust/target/{triple}/debug");
    let output = format!("{target}/deps/cross000-f00000000000000d.d");
    let repo = workspace_below_the_root();
    let invocation = format!(
        r#"{{
                "argv": ["cargo", "build", "--target", "{triple}"],
                "root": ".",
                "configuration": "",
                "started_at": 0,
                "seconds": 0.0,
                "log_start": 0,
                "log_end": 0,
                "compilations": [],
                "downloads": [],
                "execution": {{}}
            }}
            "#
    );
    repo.write(
        "velnor-invocations.jsonl",
        &invocation.lines().map(str::trim).collect::<String>(),
    );
    own_units(&repo, DEBUG, &[]);
    triple_markers(&repo, &format!("rust/target/{triple}"));
    unit(&repo, &output, "out.d: source.rs\n");
    declaration(&repo, &format!("\"{triple}\""));

    let rejected = super::velnor_ci()
        .current_dir(repo.root())
        .env("RUNNER_TEMP", repo.root())
        .args(["inputs", "audit", "--write"])
        .output()
        .unwrap_or_else(|error| unreachable!("{error}"));
    assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
    assert!(
        String::from_utf8_lossy(&rejected.stderr).contains("not a Cargo target root"),
        "{rejected:?}"
    );

    repo.write(".velnor/rust-ci.toml", "nested_target_dirs = []\n");
    let audited = super::velnor_ci()
        .current_dir(repo.root())
        .env("RUNNER_TEMP", repo.root())
        .args(["inputs", "audit", "--write"])
        .output()
        .unwrap_or_else(|error| unreachable!("{error}"));
    assert_eq!(audited.status.code(), Some(1), "{audited:?}");
    assert!(
        String::from_utf8_lossy(&audited.stderr).contains(UNMATCHED),
        "{audited:?}"
    );
}

mod custom_targets;
mod target_triples;

#[test]
fn an_existing_non_directory_nested_target_is_rejected() {
    for symlinked in [false, true] {
        let repo = workspace_below_the_root();
        own_units(&repo, DEBUG, &[]);
        declaration(&repo, "\"tests/trybuild\"");
        let target = repo.root().join("rust/target");
        let path = target.join("tests/trybuild");
        fs::create_dir_all(path.parent().unwrap_or_else(|| unreachable!()))
            .unwrap_or_else(|error| unreachable!("{error}"));
        if symlinked {
            fs::create_dir_all(target.join("real")).unwrap_or_else(|error| unreachable!("{error}"));
            std::os::unix::fs::symlink(target.join("real"), &path)
                .unwrap_or_else(|error| unreachable!("{error}"));
        } else {
            fs::write(&path, "not a directory").unwrap_or_else(|error| unreachable!("{error}"));
        }

        let output = audit(&repo, &["--write"]);
        assert_eq!(
            output.status.code(),
            Some(1),
            "symlink={symlinked}: {output:?}"
        );
        assert!(
            String::from_utf8_lossy(&output.stderr)
                .contains("must be an existing directory and not a symlink"),
            "symlink={symlinked}: {output:?}"
        );
    }
}

#[test]
fn a_nested_target_path_with_build_component_uses_its_own_profile() {
    let repo = workspace_below_the_root();
    own_units(&repo, DEBUG, &[]);
    let nested = "rust/target/tests/build/trybuild";
    declaration(&repo, "\"tests/build/trybuild\"");
    markers(&repo, nested);
    unit(
        &repo,
        &format!("{nested}/debug/build/lib-f000000000000007/build_script_build-f000000000000007.d"),
        "out.d: source.rs\n",
    );

    let output = audit(&repo, &["--write"]);
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("foreign nested Cargo target roots"),
        "{stdout}"
    );
    assert!(stdout.contains(nested), "{stdout}");
}

#[test]
fn marker_files_in_profiles_deps_and_custom_build_directories_exempt_nothing() {
    let cases = [
        (
            "rust/target/debug",
            "rust/target/debug/deps/foreign000-f00000000000000d.d",
        ),
        (
            "rust/target/debug/deps",
            "rust/target/debug/deps/foreign000-f00000000000000d.d",
        ),
        (
            "rust/target/custom/build/lib-f00000000000000e/f00000000000000e",
            "rust/target/custom/build/lib-f00000000000000e/f00000000000000e/deps/foreign000-f00000000000000d.d",
        ),
    ];
    for (directory, dep_info) in cases {
        let repo = workspace_below_the_root();
        markers(&repo, directory);
        unit(&repo, dep_info, "out.d: /foreign/trybuild/src.rs\n");

        let output = audit(&repo, &["--write"]);
        assert_eq!(output.status.code(), Some(1), "{directory}: {output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(UNMATCHED),
            "{directory}: {output:?}"
        );
    }
}

#[test]
fn a_nested_target_declaration_does_not_excuse_missing_owned_root_units() {
    let repo = workspace_below_the_root();
    own_units(&repo, DEBUG, &["lib"]);
    declaration(&repo, "\"tests/trybuild\"");
    markers(&repo, NESTED_TARGET);
    unit(
        &repo,
        &format!("{NESTED_TARGET}/debug/deps/trybuild000-f00000000000000d.d"),
        "out.d: source.rs\n",
    );

    let output = audit(&repo, &["--write"]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("for lib (rust/lib/Cargo.toml) target lib"),
        "{output:?}"
    );
}

#[test]
fn invalid_nested_target_declarations_are_rejected() {
    for (config, error) in [
        ("nested_target_dirs = [\"..\"]\n", "must not contain `..`"),
        (
            "nested_target_dirs = [\"/tmp/target/tests/trybuild\"]\n",
            "must be relative",
        ),
        (
            "nested_target_dirs = [\"tests//trybuild\"]\n",
            "must be normalized",
        ),
        (
            "nested_target_dirs = [\".\"]\n",
            "must be below the target root",
        ),
        (
            "nested_target_dirs = [\"debug\"]\n",
            "Cargo profile directory",
        ),
        (
            "nested_target_dirs = [\"tests/trybuild\", \"tests/trybuild\"]\n",
            "is duplicated",
        ),
    ] {
        let repo = workspace_below_the_root();
        repo.write(".velnor/rust-ci.toml", config);
        let output = audit(&repo, &["--write"]);
        assert_eq!(output.status.code(), Some(1), "{config}: {output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(error),
            "{config}: {output:?}"
        );
    }

    let repo = workspace_below_the_root();
    own_units_in(&repo, DEBUG, "rust/target/custom", &[]);
    repo.write(
        ".velnor/rust-ci.toml",
        "nested_target_dirs = [\"custom\"]\n",
    );
    let output = audit(&repo, &["--write"]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("not a Cargo target root"),
        "{output:?}"
    );

    let repo = workspace_below_the_root();
    own_units(&repo, DEBUG, &[]);
    declaration(&repo, "\"tests/trybuild/debug/build\"");
    unit(
        &repo,
        &format!("{NESTED_TARGET}/debug/deps/trybuild000-f00000000000000d.d"),
        "out.d: source.rs\n",
    );
    let output = audit(&repo, &["--write"]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("Cargo profile directory"),
        "{output:?}"
    );
}
