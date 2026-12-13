// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{
    BTreeSet, InputKey, InputOwner, PackageName, Repo, RepoPath, assert_conditional_module_inputs,
    assert_input_key_owned_by_app, input_path, module_repo, plan_command, unresolved,
};

#[test]
fn an_escaped_conditional_module_path_keeps_the_fallback_input_and_unresolved_owner() {
    assert_conditional_module_inputs(r"alternate\u{2e}rs", &unresolved("src/interop/mod.rs"));
}

#[test]
fn a_macro_emitting_an_excluded_file_module_keeps_rust_selected() {
    let repo = module_repo(
        "macro_rules! load { () => { #[path = \"../vendor/module.rs\"] mod platform; }; }\nload!();\n",
        "vendor/**",
        &[
            ("vendor/Cargo.toml", "[package]\nname = \"fixture\"\n"),
            (
                "vendor/module.rs",
                "pub const DATA: &str = include_str!(\"../README.md\");\n",
            ),
            (
                ".velnor/rust-ci.toml",
                "exclude = [\"vendor/**\"]\nnon_inputs = [\"vendor/module.rs\"]\n",
            ),
        ],
    );
    for changed in ["README.md", "vendor/module.rs"] {
        assert_plan_output(&plan_outputs(&repo, changed), "rust_root_mode=all");
    }
    assert_input_key_owned_by_app(
        &repo,
        &InputKey::Unresolved(RepoPath::from_static("src/lib.rs")),
    );
}

#[test]
fn an_excluded_path_dependency_keeps_its_embedded_input_without_becoming_a_ci_root() {
    let repo = module_repo(
        "pub use dep::DATA;\n",
        "vendor/**",
        &[
            (
                "Cargo.toml",
                "[package]\nname = \"app\"\nedition = \"2024\"\n\n\
                 [workspace]\nexclude = [\"vendor/dep\"]\n\n\
                 [dependencies]\ndep = { path = \"vendor/dep\" }\n",
            ),
            (
                "vendor/dep/Cargo.toml",
                "[package]\nname = \"dep\"\nedition = \"2024\"\n",
            ),
            (
                "vendor/dep/src/lib.rs",
                "#[doc = \"```rust\\nassert!(true);\\n```\"]\n\
                 pub const DATA: &str = include_str!(\"../../../README.md\");\n",
            ),
            (
                "vendor/unused/Cargo.toml",
                "[package]\nname = \"unused\"\nedition = \"2024\"\n",
            ),
            (
                "vendor/unused/src/lib.rs",
                "pub const DATA: &str = include_str!(\"../../../unused.md\");\n",
            ),
            ("unused.md", "read only by the unused dependency"),
        ],
    );
    let outputs = plan_outputs(&repo, "README.md");
    assert_plan_output(&outputs, "rust_root_mode=all");
    assert_plan_output(&outputs, "rust_root_doctests_known=false");
    assert_plan_output(&plan_outputs(&repo, "unused.md"), "rust_root_mode=none");
    let checkout =
        velnor_gen::io::read_recorded_checkout(repo.root()).unwrap_or_else(|e| unreachable!("{e}"));
    let facts = velnor_rust::detect(&checkout.view).unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(facts.rust_roots.len(), 1);
    let root = &facts.rust_roots[0];
    assert_eq!(root.manifest, RepoPath::from_static("Cargo.toml"));
    assert_eq!(root.members.len(), 1);
    assert_eq!(root.members[0].name, PackageName::from_static("app"));
    assert_eq!(
        facts.compile_inputs.get(&input_path("README.md")),
        Some(&BTreeSet::from([InputOwner::at(
            PackageName::from_static("dep"),
            RepoPath::from_static("vendor/dep/Cargo.toml"),
        )]))
    );
}

fn plan_outputs(repo: &Repo, changed: &str) -> String {
    let output = plan_command(repo)
        .args(["plan", "--changed", changed])
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap_or_else(|e| unreachable!("{e}"))
}

fn assert_plan_output(outputs: &str, expected: &str) {
    assert!(outputs.lines().any(|line| line == expected), "{outputs}");
}
