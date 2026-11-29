// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::*;

fn managed(repo: &Repo, source: &str) {
    repo.write_all(&[
        ("vendor/q/src/lib.rs", source),
        ("vendor/q/src/alternate.rs", "const DATA: &str = include_str!(\"../../../c/src/alternate.txt\");"),
        ("vendor/q/src/child/Cargo.toml", "[package]\nname = \"child\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[lib]\npath = \"mod.rs\"\n"),
        ("vendor/q/src/child/Cargo.lock", "version = 4\n"),
        ("vendor/q/src/child/mod.rs", ""),
        ("c/src/alternate.txt", "data"),
    ]);
}

#[test]
fn direct_path_replaces_conventional_module_but_conditional_path_keeps_both() {
    for conditional in [false, true] {
        let repo = repo(false);
        managed(
            &repo,
            if conditional {
                "#[cfg_attr(unix, path = \"alternate.rs\")] mod child;"
            } else {
                "#[path = \"alternate.rs\"] mod child;"
            },
        );
        let output = plan_values(&repo, plan_command(&repo), "vendor/q/src/child/mod.rs");
        assert!(
            output.contains("rust_vendor_q_src_child_mode=all\n"),
            "{output}"
        );
        assert!(
            output.contains(if conditional {
                "rust_b_mode=all\n"
            } else {
                "rust_b_mode=none\n"
            }),
            "{output}"
        );
        let output = plan_values(&repo, plan_command(&repo), "c/src/alternate.txt");
        assert!(
            output.contains("rust_b_mode=all\n") && output.contains("rust_c_mode=all\n"),
            "{output}"
        );
    }
}

#[test]
fn module_symlink_to_an_independent_workspace_fails_closed() {
    let repo = repo(false);
    repo.write_all(&[
        ("vendor/q/src/lib.rs", "mod child;"),
        ("outside/Cargo.toml", "[package]\nname = \"outside\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[lib]\npath = \"mod.rs\"\n"),
        ("outside/Cargo.lock", "version = 4\n"),
        ("outside/mod.rs", "const DATA: &str = include_str!(\"../c/src/alias.txt\");"),
        ("c/src/alias.txt", "data"),
    ]);
    std::os::unix::fs::symlink("../../../outside", repo.root().join("vendor/q/src/child"))
        .unwrap_or_else(|error| unreachable!("{error}"));
    repo.git(&["add", "--all"]);
    for path in ["outside/mod.rs", "c/src/alias.txt"] {
        let output = plan_values(&repo, plan_command(&repo), path);
        assert!(output.contains("rust_b_mode=all\n"), "{output}");
    }
    let view =
        velnor_gen::io::read_checkout(repo.root()).unwrap_or_else(|error| unreachable!("{error}"));
    let (files, _) =
        velnor_gen::expected_with_notes(&view.view).unwrap_or_else(|error| unreachable!("{error}"));
    let text = files
        .get(
            &velnor_model::RepoPath::new(".github/workflows/ci.yml")
                .unwrap_or_else(|error| unreachable!("{error}")),
        )
        .unwrap_or_else(|| unreachable!());
    assert!(
        crate::io_sample_roundtrip::lane(text, "rust-c")
            .unwrap_or_else(|| unreachable!())
            .contains("sparse-checkout: |")
    );
}

#[test]
fn empty_inline_modules_are_bounded_but_nested_out_of_line_modules_fail_closed() {
    let repo = repo(false);
    managed(&repo, "#[cfg(test)] mod tests {} ");
    let output = plan_values(&repo, plan_command(&repo), "c/src/lib.rs");
    assert!(
        output.contains("rust_b_mode=none\n") && output.contains("rust_c_mode=all\n"),
        "{output}"
    );
    let view =
        velnor_gen::io::read_checkout(repo.root()).unwrap_or_else(|error| unreachable!("{error}"));
    let (files, _) =
        velnor_gen::expected_with_notes(&view.view).unwrap_or_else(|error| unreachable!("{error}"));
    let text = files
        .get(
            &velnor_model::RepoPath::new(".github/workflows/ci.yml")
                .unwrap_or_else(|error| unreachable!("{error}")),
        )
        .unwrap_or_else(|| unreachable!());
    assert!(
        crate::io_sample_roundtrip::lane(text, "rust-b")
            .unwrap_or_else(|| unreachable!())
            .contains("sparse-checkout: |")
    );
    repo.write_all(&[
        ("vendor/q/src/lib.rs", "mod inline { mod child; }"),
        ("vendor/q/src/inline/child.rs", ""),
    ]);
    let output = plan_values(&repo, plan_command(&repo), "c/src/lib.rs");
    assert!(output.contains("rust_b_mode=all\n"), "{output}");
}
