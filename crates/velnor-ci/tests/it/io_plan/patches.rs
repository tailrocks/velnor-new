// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::process::Command;

use super::{plan_command, plan_repo, selected, stale_plan_command};
use crate::io::Repo;

mod path_attributes;

pub(super) fn plan_values(repo: &Repo, mut command: Command, changed: &str) -> String {
    let outputs = repo.root().join("github-output");
    fs::write(&outputs, "").unwrap_or_else(|e| unreachable!("{e}"));
    let output = command
        .args(["plan", "--changed", changed])
        .env("GITHUB_OUTPUT", &outputs)
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(output.status.success(), "{output:?}");
    fs::read_to_string(outputs).unwrap_or_else(|e| unreachable!("{e}"))
}

#[test]
fn changing_a_local_patch_selects_workspace_consumers_through_registry_dependencies() {
    let repo = Repo::new("transitive-local-patch");
    repo.write_all(&[
        ("mise.toml", "[tools]\nrust = \"1.100.0\"\n"),
        (".velnor/rust-ci.lock", &include_str!("../../../../../generator/samples/helper-lock/view/.velnor/rust-ci.lock").replace("0.1.81", "0.1.126")),
        (
            "Cargo.toml",
            "[workspace]\nmembers = [\"app\", \"direct\", \"patched\", \"unrelated\", \"other*\"]\nresolver = \"3\"\n\n[patch.crates-io]\npatched = { path = \"patched\" }\n",
        ),
        (
            "Cargo.lock",
            r#"version = 4

[[package]]
name = "app"
version = "1.0.0"
dependencies = ["wrapper"]

[[package]]
name = "direct"
version = "1.0.0"
dependencies = ["patched"]

[[package]]
name = "other-a"
version = "1.0.0"

[[package]]
name = "other-b"
version = "1.0.0"
dependencies = ["other-c"]

[[package]]
name = "other-c"
version = "1.0.0"

[[package]]
name = "patched"
version = "1.0.0"

[[package]]
name = "serde"
version = "1.0.0"
source = "registry+https://github.com/rust-lang/crates.io-index"

[[package]]
name = "unrelated"
version = "1.0.0"
dependencies = ["serde"]

[[package]]
name = "wrapper"
version = "1.0.0"
source = "registry+https://github.com/rust-lang/crates.io-index"
dependencies = ["patched"]
"#,
        ),
    ]);
    for (name, dependencies) in [
        (
            "app",
            "\n[target.'cfg(unix)'.dev-dependencies]\nalias = { package = \"wrapper\", version = \"1.0\" }\n",
        ),
        ("direct", "\n[build-dependencies]\npatched = \"1.0\"\n"),
        ("patched", ""),
        ("unrelated", "\n[dependencies]\nserde = \"1.0\"\n"),
        ("other-a", ""),
        (
            "other-b",
            "\n[dependencies]\nother-c = { path = \"../other-c\" }\n",
        ),
        ("other-c", ""),
    ] {
        repo.write(
            &format!("{name}/Cargo.toml"),
            &format!("[package]\nname = \"{name}\"\nversion = \"1.0.0\"\nedition = \"2024\"\n{dependencies}"),
        );
        repo.write(&format!("{name}/src/lib.rs"), "");
    }

    let expected = "rust_root_package_args=-p app -p direct -p patched\n";
    let output = plan_values(&repo, plan_command(&repo), "patched/src/lib.rs");
    assert!(output.contains(expected), "{output}");
    assert!(!output.contains("unrelated"), "{output}");
    let explanation = stale_plan_command(&repo)
        .args(["plan", "--explain", "--changed", "patched/src/lib.rs"])
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(explanation.status.success(), "{explanation:?}");
    let explanation = selected(&explanation);
    assert!(
        explanation
            .lines()
            .any(|line| line == "  app possible-patch-dependency:patched"),
        "{explanation}"
    );
    assert!(
        explanation
            .lines()
            .any(|line| line == "  direct depends-on:patched"),
        "{explanation}"
    );
    let output = plan_values(&repo, stale_plan_command(&repo), "other-a/src/lib.rs");
    assert!(
        output.contains("rust_root_package_args=-p other-a\n"),
        "{output}"
    );

    repo.write("Cargo.lock", "version = 4\n");
    let output = plan_values(&repo, stale_plan_command(&repo), "patched/src/lib.rs");
    assert!(output.contains(expected), "{output}");
}

#[test]
fn changing_a_local_patch_does_not_select_a_same_name_different_version_package() {
    let repo = Repo::new("same-name-local-package");
    repo.write_all(&[
        ("mise.toml", "[tools]\nrust = \"1.100.0\"\n"),
        ("Cargo.toml", "[workspace]\nmembers = [\"patched\", \"same-name\"]\nresolver = \"3\"\n\n[patch.crates-io]\npatched = { path = \"patched\" }\n"),
        ("Cargo.lock", "version = 4\n\n[[package]]\nname = \"patched\"\nversion = \"1.0.0\"\n\n[[package]]\nname = \"patched\"\nversion = \"2.0.0\"\n"),
        ("patched/Cargo.toml", "[package]\nname = \"patched\"\nversion = \"1.0.0\"\nedition = \"2024\"\n"),
        ("patched/src/lib.rs", ""),
        ("same-name/Cargo.toml", "[package]\nname = \"patched\"\nversion = \"2.0.0\"\nedition = \"2024\"\n"),
        ("same-name/src/lib.rs", ""),
    ]);
    let output = plan_values(&repo, plan_command(&repo), "patched/src/lib.rs");
    assert_eq!(output.matches("-p patched").count(), 1, "{output}");
}

#[test]
fn a_0_1_125_helper_pin_keeps_broad_local_patch_selection() {
    let repo = Repo::new("legacy-local-patch-selection");
    repo.write_all(&[
        ("mise.toml", "[tools]\nrust = \"1.100.0\"\n"),
        (".velnor/rust-ci.lock", &include_str!("../../../../../generator/samples/helper-lock/view/.velnor/rust-ci.lock").replace("0.1.81", "0.1.125")),
        ("Cargo.toml", "[workspace]\nmembers = [\"patched\", \"unrelated\"]\nresolver = \"3\"\n\n[patch.crates-io]\npatched = { path = \"patched\" }\n"),
        ("Cargo.lock", "version = 4\n\n[[package]]\nname = \"patched\"\nversion = \"1.0.0\"\n\n[[package]]\nname = \"unrelated\"\nversion = \"1.0.0\"\n"),
        ("patched/Cargo.toml", "[package]\nname = \"patched\"\nversion = \"1.0.0\"\nedition = \"2024\"\n"),
        ("patched/src/lib.rs", ""),
        ("unrelated/Cargo.toml", "[package]\nname = \"unrelated\"\nversion = \"1.0.0\"\nedition = \"2024\"\n"),
        ("unrelated/src/lib.rs", ""),
    ]);
    let output = plan_values(&repo, plan_command(&repo), "patched/src/lib.rs");
    assert!(
        output.contains("rust_root_package_args=-p patched -p unrelated\n"),
        "{output}"
    );
}

fn nested_patch_repo() -> Repo {
    let repo = plan_repo("nested-local-patch");
    repo.write_all(&[
        (
            "Cargo.toml",
            "[workspace]\nmembers = [\"a\", \"b\", \"c\", \"d\", \"e\", \"f\"]\nexclude = [\"tools\", \"a/vendor/patched\", \"a/vendor/helper\"]\nresolver = \"3\"\n\n[patch.crates-io]\npatched = { path = \"a/vendor/patched\" }\n",
        ),
        (".velnor/rust-ci.toml", "exclude = [\"a/vendor/patched/Cargo.toml\", \"a/vendor/helper/Cargo.toml\"]\n"),
        ("a/vendor/patched/Cargo.toml", "[package]\nname = \"patched\"\nversion = \"1.0.0\"\nedition = \"2024\"\n\n[dependencies]\nhelper = { path = \"../helper\" }\n"),
        ("a/vendor/patched/src/lib.rs", ""),
        ("a/vendor/helper/Cargo.toml", "[package]\nname = \"helper\"\nedition = \"2024\"\n"),
        ("a/vendor/helper/src/lib.rs", ""),
        ("b/Cargo.toml", "[package]\nname = \"b\"\nedition = \"2024\"\n\n[dependencies]\nwrapper = \"1.0\"\n"),
        ("c/Cargo.toml", "[package]\nname = \"c\"\nedition = \"2024\"\n"),
        ("c/src/lib.rs", ""),
        ("d/Cargo.toml", "[package]\nname = \"d\"\nedition = \"2024\"\n"),
        ("d/src/lib.rs", ""),
        ("e/Cargo.toml", "[package]\nname = \"e\"\nedition = \"2024\"\n"),
        ("e/src/lib.rs", ""),
        ("f/Cargo.toml", "[package]\nname = \"f\"\nedition = \"2024\"\n"),
        ("f/src/lib.rs", ""),
        ("tools/Cargo.toml", "[package]\nname = \"t\"\nedition = \"2024\"\n\n[dependencies]\nwrapper = \"1.0\"\n"),
    ]);
    repo
}

#[test]
fn a_nested_excluded_patch_selects_consumers_in_its_applicable_workspace() {
    let repo = nested_patch_repo();
    for output in [
        plan_values(&repo, plan_command(&repo), "a/vendor/helper/src/lib.rs"),
        plan_values(
            &repo,
            stale_plan_command(&repo),
            "a/vendor/patched/src/lib.rs",
        ),
    ] {
        assert!(
            output.contains("rust_root_package_args=-p a -p b\n"),
            "{output}"
        );
        assert!(output.contains("rust_tools_mode=none\n"), "{output}");
    }
}

#[test]
fn a_patch_with_a_library_target_outside_its_directory_still_selects_consumers() {
    let repo = nested_patch_repo();
    repo.write_all(&[
        (
            "a/vendor/patched/Cargo.toml",
            "[package]\nname = \"patched\"\nversion = \"1.0.0\"\nedition = \"2024\"\n\n[lib]\npath = \"../../src/shared.rs\"\n",
        ),
        ("a/src/shared.rs", ""),
    ]);
    let output = plan_values(&repo, plan_command(&repo), "a/src/shared.rs");
    assert!(
        output.contains("rust_root_package_args=-p a -p b\n"),
        "{output}"
    );
    assert!(output.contains("rust_tools_mode=none\n"), "{output}");
}

#[test]
fn a_patch_path_attribute_selects_consumers_of_the_shared_source() {
    let repo = nested_patch_repo();
    repo.write_all(&[
        (
            "a/vendor/patched/src/lib.rs",
            "#[path = \"../../../src/shared.rs\"] mod shared;\n",
        ),
        ("a/src/shared.rs", ""),
    ]);
    let output = plan_values(&repo, plan_command(&repo), "a/src/shared.rs");
    assert!(
        output.contains("rust_root_package_args=-p a -p b\n"),
        "{output}"
    );
    assert!(output.contains("rust_tools_mode=none\n"), "{output}");
    let output = plan_values(&repo, plan_command(&repo), "c/src/lib.rs");
    assert!(output.contains("rust_root_package_args=-p c\n"), "{output}");
}

#[test]
fn an_inline_module_path_cannot_hide_a_patch_input() {
    let repo = nested_patch_repo();
    repo.write_all(&[
        (
            "a/vendor/patched/src/lib.rs",
            "mod inline { #[path = \"../../../shared.rs\"] mod shared; }",
        ),
        ("a/vendor/patched/src/inline/anchor.txt", ""),
        ("a/vendor/shared.rs", ""),
        ("a/shared.rs", ""),
    ]);
    let output = plan_values(&repo, plan_command(&repo), "a/vendor/shared.rs");
    assert!(
        output.contains("-p b") || output.contains("rust_root_mode=all\n"),
        "{output}"
    );
}

#[test]
fn a_patch_file_used_by_another_workspaces_configuration_selects_that_workspace() {
    let repo = nested_patch_repo();
    repo.write_all(&[
        (".velnor/rust-ci.toml", "exclude = [\"a/vendor/patched/Cargo.toml\", \"a/vendor/helper/Cargo.toml\", \"tools/checker/vendor/patched/Cargo.toml\"]\n\n[[check_configurations]]\nroot = \"tools\"\nconfigurations = \"checker/vendor/patched/checks.json\"\n"),
        ("tools/Cargo.toml", "[workspace]\nmembers = [\"checker\"]\nexclude = [\"checker/vendor/patched\"]\nresolver = \"3\"\n"),
        ("tools/checker/Cargo.toml", "[package]\nname = \"checker\"\nedition = \"2024\"\n"),
        ("tools/checker/src/lib.rs", ""),
        ("tools/checker/vendor/patched/checks.json", "{}"),
        ("tools/checker/vendor/patched/Cargo.toml", "[package]\nname = \"patched\"\nversion = \"1.0.0\"\nedition = \"2024\"\n"),
        ("tools/checker/vendor/patched/src/lib.rs", ""),
        ("other/Cargo.toml", "[package]\nname = \"other\"\nedition = \"2024\"\n"),
        ("other/Cargo.lock", "version = 4\n"),
        ("other/src/lib.rs", ""),
        ("Cargo.toml", "[workspace]\nmembers = [\"a\", \"b\", \"c\", \"d\", \"e\", \"f\"]\nexclude = [\"tools\", \"other\", \"a/vendor/patched\", \"a/vendor/helper\"]\nresolver = \"3\"\n\n[patch.crates-io]\npatched = { path = \"tools/checker/vendor/patched\" }\n"),
    ]);
    let output = plan_values(
        &repo,
        plan_command(&repo),
        "tools/checker/vendor/patched/checks.json",
    );
    assert!(!output.contains("rust_tools_mode=none\n"), "{output}");
    assert!(!output.contains("rust_root_mode=none\n"), "{output}");
    assert!(output.contains("rust_other_mode=all\n"), "{output}");
    let output = plan_values(
        &repo,
        plan_command(&repo),
        "tools/checker/vendor/patched/src/lib.rs",
    );
    assert!(output.contains("rust_root_package_args=-p b\n"), "{output}");
    assert!(output.contains("rust_other_mode=none\n"), "{output}");
}

#[test]
fn an_excluded_top_level_patch_can_read_a_source_owned_by_another_workspace() {
    let repo = Repo::new("excluded-root-local-patch");
    repo.write_all(&[
        ("mise.toml", "[tools]\nrust = \"1.100.0\"\n"),
        (".velnor/rust-ci.toml", "exclude = [\"Cargo.toml\"]\n"),
        (
            "Cargo.toml",
            "[package]\nname = \"patched\"\nversion = \"1.0.0\"\nedition = \"2024\"\n\n[lib]\npath = \"tools/src/shared.rs\"\n",
        ),
        (
            "consumer/Cargo.toml",
            "[package]\nname = \"app\"\nedition = \"2024\"\n\n[dependencies]\nwrapper = \"1.0\"\n\n[patch.crates-io]\npatched = { path = \"..\" }\n",
        ),
        ("consumer/Cargo.lock", "version = 4\n"),
        ("consumer/src/lib.rs", ""),
        ("tools/src/shared.rs", ""),
    ]);
    for root in ["tools", "other"] {
        repo.write_all(&[
            (
                &format!("{root}/Cargo.toml"),
                &format!("[package]\nname = \"{root}\"\nedition = \"2024\"\n"),
            ),
            (&format!("{root}/Cargo.lock"), "version = 4\n"),
            (&format!("{root}/src/lib.rs"), ""),
        ]);
    }
    let output = plan_values(&repo, plan_command(&repo), "tools/src/shared.rs");
    assert!(output.contains("rust_consumer_mode=all\n"), "{output}");
    assert!(output.contains("rust_tools_mode=all\n"), "{output}");
    assert!(output.contains("rust_other_mode=none\n"), "{output}");
}

#[test]
fn an_excluded_patch_follows_recursive_literal_includes() {
    let repo = nested_patch_repo();
    repo.write_all(&[
        ("a/vendor/patched/src/lib.rs", "include!(\"bridge.rs\");\n"),
        (
            "a/vendor/patched/src/bridge.rs",
            "include!(\"../../../src/shared.rs\");\n",
        ),
        ("a/src/shared.rs", ""),
    ]);

    let output = plan_values(&repo, plan_command(&repo), "a/src/shared.rs");
    assert!(
        output.contains("rust_root_package_args=-p a -p b\n"),
        "{output}"
    );
    assert!(output.contains("rust_tools_mode=none\n"), "{output}");
    let output = plan_values(&repo, stale_plan_command(&repo), "c/src/lib.rs");
    assert!(output.contains("rust_root_package_args=-p c\n"), "{output}");
    assert!(output.contains("rust_tools_mode=none\n"), "{output}");
}

#[test]
fn an_excluded_patch_with_an_unresolved_include_selects_possible_consumers() {
    let repo = nested_patch_repo();
    repo.write_all(&[
        (
            "a/vendor/patched/src/lib.rs",
            "include!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/../../src/shared.rs\"));\n",
        ),
        ("a/src/shared.rs", ""),
    ]);

    let output = plan_values(&repo, plan_command(&repo), "c/src/lib.rs");
    assert!(
        output.contains("rust_root_package_args=-p a -p b -p c\n"),
        "{output}"
    );
    assert!(output.contains("rust_tools_mode=none\n"), "{output}");
}

#[test]
fn a_patch_at_the_repository_root_leaves_unknown_paths_global() {
    patch_root_leaves_unknown_paths_global("");
}

#[test]
fn a_patch_at_a_nested_workspace_root_leaves_unknown_paths_global() {
    patch_root_leaves_unknown_paths_global("nested/");
}

fn patch_root_leaves_unknown_paths_global(folder: &str) {
    let repo = Repo::new("root-local-patch");
    let manifest = format!("{folder}Cargo.toml");
    let changed = format!("{folder}generate.txt");
    repo.write_all(&[
        ("mise.toml", "[tools]\nrust = \"1.100.0\"\n"),
        (
            &manifest,
            "[package]\nname = \"patched\"\nversion = \"1.0.0\"\nedition = \"2024\"\n\n[workspace]\nexclude = [\"tools\"]\nresolver = \"3\"\n\n[patch.crates-io]\npatched = { path = \".\" }\n",
        ),
        (&format!("{folder}Cargo.lock"), "version = 4\n"),
        (&format!("{folder}src/lib.rs"), ""),
        ("tools/Cargo.toml", "[package]\nname = \"t\"\nedition = \"2024\"\n"),
        ("tools/Cargo.lock", "version = 4\n"),
        ("tools/src/lib.rs", ""),
        (&changed, "data\n"),
    ]);
    let output = plan_command(&repo)
        .args(["plan", "--explain", "--changed", &changed])
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(output.status.success(), "{output:?}");
    let expected = format!(
        "{manifest}: all:unknown-path:{changed}\ntools/Cargo.toml: all:unknown-path:{changed}\n"
    );
    assert!(selected(&output).starts_with(&expected), "{output:?}");
}
