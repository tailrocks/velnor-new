// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn unrelated_attribute_path_expression_does_not_select_its_owner() {
    let repo = nested_patch_repo();
    repo.write(
        "a/src/lib.rs",
        "#[error(\"prepare the work directory {}: {source}\", path.display())] struct E;\n#[cfg_attr(unix, cfg_attr(unix, error(\"{}\", path == expected)))] struct F;\n#[cfg_attr(all(unix, path = \"probe\"), allow(dead_code))] struct G;",
    );
    let output = plan_values(&repo, plan_command(&repo), "c/src/lib.rs");
    assert!(output.contains("rust_root_package_args=-p c\n"), "{output}");
    assert!(output.contains("rust_tools_mode=none\n"), "{output}");
}

#[test]
fn conditional_patch_path_and_unresolved_path_are_conservative() {
    let repo = nested_patch_repo();
    repo.write_all(&[
        (
            "a/vendor/patched/src/lib.rs",
            "#[r#cfg_attr(unix, cfg_attr(unix, r#path = \"../../../src/shared.rs\"))] mod shared;",
        ),
        ("a/src/shared.rs", ""),
    ]);
    let output = plan_values(&repo, plan_command(&repo), "a/src/shared.rs");
    assert!(
        output.contains("rust_root_package_args=-p a -p b\n"),
        "{output}"
    );
    repo.write(
        "a/vendor/patched/src/lib.rs",
        "#[path = concat!(\"shared.rs\")] mod shared;",
    );
    let output = plan_values(&repo, plan_command(&repo), "c/src/lib.rs");
    assert!(
        output.contains("-p b") || output.contains("rust_root_mode=all\n"),
        "{output}"
    );
    assert!(
        output.contains("-p c") || output.contains("rust_root_mode=all\n"),
        "{output}"
    );
}

#[test]
fn a_non_rs_patch_target_reads_shared_files() {
    let repo = nested_patch_repo();
    repo.write_all(&[
        ("a/vendor/patched/Cargo.toml", "[package]\nname = \"patched\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[lib]\npath = \"src/entry.txt\"\n"),
        ("a/vendor/patched/src/entry.txt", "const DATA: &str = include_str!(\"../../../src/shared.txt\");"),
        ("a/src/shared.txt", "data"),
    ]);
    let output = plan_values(&repo, plan_command(&repo), "a/src/shared.txt");
    assert!(
        output.contains("rust_root_package_args=-p a -p b\n"),
        "{output}"
    );
    assert!(output.contains("rust_tools_mode=none\n"), "{output}");
    let output = plan_values(&repo, plan_command(&repo), "c/src/lib.rs");
    assert!(output.contains("rust_root_package_args=-p c\n"), "{output}");
    repo.write(
        "a/vendor/patched/src/entry.txt",
        "const DATA: &str = include_str!(concat!(\"../../../src/\", \"shared.txt\"));",
    );
    let output = plan_values(&repo, plan_command(&repo), "c/src/lib.rs");
    assert!(
        output.contains("-p b") || output.contains("rust_root_mode=all\n"),
        "{output}"
    );
}
