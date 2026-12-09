// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;

use velnor_model::{InputKey, InputOwner, PackageName, RepoPath};

use crate::io::Repo;
use crate::io_plan::{plan_command, plan_repo};

mod excluded_inputs;

fn run(changed: &str, event: Option<&str>, name: &str) -> (String, String) {
    let repo = plan_repo(name);
    let outputs = repo.root().join("github-output");
    let summary = repo.root().join("step-summary");
    let mut command = plan_command(&repo);
    command
        .args(["plan", "--changed", changed])
        .env("GITHUB_OUTPUT", &outputs)
        .env("GITHUB_STEP_SUMMARY", &summary);
    if let Some(event) = event {
        command.env("GITHUB_EVENT_NAME", event);
    }
    let output = command.output().unwrap_or_else(|e| unreachable!("{e}"));
    assert!(output.status.success(), "{output:?}");
    (
        fs::read_to_string(&outputs).unwrap_or_else(|e| unreachable!("{e}")),
        fs::read_to_string(&summary).unwrap_or_else(|e| unreachable!("{e}")),
    )
}

#[test]
fn the_summary_lists_each_selected_package_with_its_reason_and_lanes() {
    let (_, summary) = run("a/src/lib.rs", None, "summary-some");
    assert_eq!(
        summary,
        "Cargo.toml: some packages\n\n| Package | Reason | Lanes |\n|---|---|---|\n| a | changed:a/src/lib.rs | lint, test |\n\n**all:most-packages:1** (tools/Cargo.toml)\n\n| Package | Reason | Lanes |\n|---|---|---|\n| t | depends-on:a | lint, test, docs |\n\n"
    );
}

#[test]
fn a_root_that_selects_everything_starts_with_its_trigger_in_bold() {
    let (_, summary) = run("rust-toolchain.toml", None, "summary-all");
    assert!(
        summary.starts_with("**all:toolchain-file:rust-toolchain.toml** (Cargo.toml)\n\n"),
        "{summary}"
    );
    assert!(summary.contains("| a | every package runs | lint, test |"));
}

#[test]
fn a_root_that_selects_nothing_says_so_and_expects_no_tests() {
    let (outputs, summary) = run("docs/goals.md", None, "summary-none");
    assert!(summary.contains("no package selected"), "{summary}");
    assert!(outputs.contains("rust_root_tests=skip\n"), "{outputs}");
    assert!(outputs.contains("rust_tools_tests=skip\n"), "{outputs}");
}

#[test]
fn a_selected_root_expects_its_tests() {
    let (outputs, _) = run("a/src/lib.rs", None, "summary-tests");
    assert!(outputs.contains("rust_root_tests=run\n"), "{outputs}");
}

#[test]
fn plan_says_a_doctest_is_known_only_when_a_fenced_example_was_found() {
    let repo = plan_repo("doctests-known");
    let known = |repo: &Repo| {
        let outputs = repo.root().join("known");
        fs::write(&outputs, "").unwrap_or_else(|e| unreachable!("{e}"));
        let output = plan_command(repo)
            .args(["plan", "--changed", "rust-toolchain.toml"])
            .env("GITHUB_OUTPUT", &outputs)
            .output()
            .unwrap_or_else(|e| unreachable!("{e}"));
        assert!(output.status.success(), "{output:?}");
        fs::read_to_string(&outputs)
            .unwrap_or_else(|e| unreachable!("{e}"))
            .lines()
            .filter(|line| line.contains("_doctests"))
            .flat_map(|line| [line, " "])
            .collect::<String>()
    };
    repo.write("a/src/lib.rs", "/// Adds one.\npub fn f() {}\n");
    assert_eq!(
        known(&repo),
        "rust_root_doctests=skip rust_root_doctests_known=false rust_tools_doctests=skip rust_tools_doctests_known=false "
    );
    repo.write(
        "tools/Cargo.toml",
        "[package]\nname = \"t\"\nedition = \"2024\"\n\n[dependencies]\na = { path = \"../a\" }\nserde_derive = \"1\"\n",
    );
    repo.write(
        "a/src/lib.rs",
        "/// ```\n/// assert!(true);\n/// ```\npub fn f() {}\n",
    );
    assert!(
        known(&repo).contains("rust_root_doctests=run rust_root_doctests_known=true "),
        "{}",
        known(&repo)
    );
}

#[test]
fn excluded_patch_sources_do_not_make_workspace_doctests_known() {
    let repo = Repo::new("excluded-patch-doctests");
    let fenced = "/// ```rust\n/// assert!(true);\n/// ```\npub fn example() {}\n";
    repo.write_all(&[
        ("mise.toml", "[tools]\nrust = \"1.99.1\"\n"),
        (
            "Cargo.toml",
            "[package]\nname = \"app\"\nedition = \"2024\"\n\n\
             [workspace]\nexclude = [\"vendor/sqlx-sqlite\"]\n\n\
             [dependencies]\nsqlx-sqlite = \"0.1\"\n\n\
             [patch.crates-io]\nsqlx-sqlite = { path = \"vendor/sqlx-sqlite\" }\n",
        ),
        ("Cargo.lock", "version = 4\n"),
        ("src/lib.rs", "pub fn app() {}\n"),
        (
            "vendor/sqlx-sqlite/Cargo.toml",
            "[package]\nname = \"sqlx-sqlite\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        ),
        (
            "vendor/sqlx-sqlite/src/lib.rs",
            &format!("{fenced}mod examples {{ include!(\"examples.rs\"); }}\n"),
        ),
        ("vendor/sqlx-sqlite/src/examples.rs", fenced),
    ]);
    for excluded in ["vendor/sqlx-sqlite/**", "vendor/sqlx-sqlite/Cargo.toml"] {
        repo.write(
            ".velnor/rust-ci.toml",
            &format!("exclude = [\"{excluded}\"]\n"),
        );
        assert_root_doctests_known(&repo, false);
    }

    for (library, module) in [
        ("mod examples;\n", fenced),
        ("include!(\"../vendor/sqlx-sqlite/src/examples.rs\");\n", ""),
    ] {
        repo.write_all(&[("src/lib.rs", library), ("src/examples.rs", module)]);
        assert_root_doctests_known(&repo, true);
    }
}

#[test]
fn a_crate_excluded_as_a_root_still_has_doctests_as_a_workspace_member() {
    let repo = Repo::new("excluded-member-doctests");
    repo.write_all(&[
        ("mise.toml", "[tools]\nrust = \"1.99.1\"\n"),
        (
            "Cargo.toml",
            "[workspace]\nmembers = [\"vendor/sqlx-sqlite\"]\nresolver = \"3\"\n",
        ),
        ("Cargo.lock", "version = 4\n"),
        (
            ".velnor/rust-ci.toml",
            "exclude = [\"vendor/sqlx-sqlite/**\"]\n",
        ),
        (
            "vendor/sqlx-sqlite/Cargo.toml",
            "[package]\nname = \"sqlx-sqlite\"\nedition = \"2024\"\n",
        ),
        ("vendor/sqlx-sqlite/src/lib.rs", "mod examples;\n"),
        (
            "vendor/sqlx-sqlite/src/examples.rs",
            "/// ```rust\n/// assert!(true);\n/// ```\npub fn example() {}\n",
        ),
    ]);
    assert_root_doctests_known(&repo, true);
}

#[test]
fn a_module_inside_an_excluded_nested_crate_keeps_its_doctests_and_inputs() {
    assert_excluded_module(
        "mod interop;\n",
        "src/interop/Cargo.toml",
        &[
            ("src/interop/Cargo.toml", "[package]\nname = \"other\"\n"),
            ("src/interop/mod.rs", DOCUMENTED_INPUT),
        ],
    );
}

#[test]
fn an_explicit_path_into_an_excluded_directory_keeps_child_doctests_and_inputs() {
    for extension in ["rs", "inc"] {
        let module = format!("vendor/sqlx-sqlite/examples.{extension}");
        let retained = format!("#[path = \"../{module}\"]\nmod examples;\n");
        assert_excluded_module(
            "#[path = \"retained.rs\"]\nmod retained;\n",
            "vendor/**",
            &[
                (
                    "vendor/sqlx-sqlite/Cargo.toml",
                    "[package]\nname = \"sqlx-sqlite\"\n",
                ),
                ("src/retained.rs", &retained),
                (&module, "mod child;\n"),
                ("vendor/sqlx-sqlite/child.rs", DOCUMENTED_INPUT),
            ],
        );
    }
}

#[test]
fn an_explicit_module_does_not_load_an_excluded_child_under_its_filename() {
    let repo = module_repo(
        "#[path = \"wrapper.rs\"]\nmod alias;\n",
        "src/wrapper/**",
        &[
            ("src/wrapper.rs", "mod child;\n"),
            ("src/child.rs", "pub fn actual_child() {}\n"),
            ("src/wrapper/Cargo.toml", "[package]\nname = \"decoy\"\n"),
            ("src/wrapper/child.rs", DOCUMENTED_INPUT),
        ],
    );
    assert_root_doctests_known(&repo, false);
    assert!(input_key_owners(&repo, &input_path("README.md")).is_none());
}

#[test]
fn an_excluded_module_reached_only_from_a_binary_does_not_supply_library_doctests() {
    let repo = module_repo(
        "",
        "src/interop/Cargo.toml",
        &[
            ("src/main.rs", "mod interop;\nfn main() {}\n"),
            ("src/interop/Cargo.toml", "[package]\nname = \"other\"\n"),
            ("src/interop/mod.rs", DOCUMENTED_INPUT),
        ],
    );
    assert_root_doctests_known(&repo, false);
    assert_input_owned_by_app(&repo, "README.md");
}

#[test]
fn conditional_module_paths_keep_inputs_from_both_excluded_alternatives() {
    assert_conditional_module_inputs("alternate.rs", &input_path("README.md"));
}

#[test]
fn an_escaped_conditional_module_path_keeps_the_fallback_input_and_unresolved_owner() {
    assert_conditional_module_inputs(r"alternate\u{2e}rs", &InputKey::Unresolved);
}

fn assert_conditional_module_inputs(alternate: &str, expected: &InputKey) {
    let repo = module_repo(
        "mod interop;\n",
        "src/interop/Cargo.toml",
        &[
            ("Cargo.toml", MODULE_FEATURE_MANIFEST),
            ("src/interop/Cargo.toml", "[package]\nname = \"other\"\n"),
            (
                "src/interop/mod.rs",
                &format!(
                    "#[cfg_attr(feature = \"alternate\", path = \"{alternate}\")]\nmod platform;\n\
                 #[allow(unused_attributes)]\n#[path = \"chosen.rs\"]\n\
                 #[cfg_attr(feature = \"alternate\", path = \"decoy.rs\")]\nmod fixed;\n"
                ),
            ),
            ("src/interop/alternate.rs", DOCUMENTED_INPUT),
            (
                "src/interop/platform.rs",
                "pub const DATA: &str = include_str!(\"../../fallback.txt\");\n",
            ),
            (
                "src/interop/chosen.rs",
                "pub const DATA: &str = include_str!(\"../../chosen.txt\");\n",
            ),
            (
                "src/interop/decoy.rs",
                "pub const DATA: &str = include_str!(\"../../decoy.txt\");\n",
            ),
            ("fallback.txt", "fallback"),
            ("chosen.txt", "chosen"),
            ("decoy.txt", "decoy"),
        ],
    );
    assert_root_doctests_known(&repo, false);
    assert_input_key_owned_by_app(&repo, expected);
    assert_input_owned_by_app(&repo, "fallback.txt");
    assert_input_owned_by_app(&repo, "chosen.txt");
    assert!(input_key_owners(&repo, &input_path("decoy.txt")).is_none());
}

#[test]
fn many_conditional_inline_paths_keep_an_unresolved_workspace_input() {
    let repo = Repo::new("conditional-inline-paths");
    let mut library = String::new();
    let mut ordinary = String::from("src");
    let mut alternate = ordinary.clone();
    for level in 0..9 {
        writeln!(
            library,
            "#[cfg_attr(feature = \"alternate\", path = \"alternate{level}\")]\nmod scope{level} {{"
        )
        .unwrap_or_else(|e| unreachable!("{e}"));
        write!(ordinary, "/scope{level}").unwrap_or_else(|e| unreachable!("{e}"));
        write!(alternate, "/alternate{level}").unwrap_or_else(|e| unreachable!("{e}"));
    }
    library.push_str("mod leaf;\n");
    library.push_str(&"}\n".repeat(9));
    repo.write_all(&[
        ("mise.toml", "[tools]\nrust = \"1.99.1\"\n"),
        ("Cargo.toml", MODULE_FEATURE_MANIFEST),
        ("Cargo.lock", "version = 4\n"),
        ("src/lib.rs", &library),
        (&format!("{ordinary}/leaf.rs"), ""),
        (&format!("{alternate}/leaf.rs"), ""),
    ]);
    let outputs = root_plan_outputs(&repo);
    assert_input_key_owned_by_app(&repo, &InputKey::Unresolved);
    for line in [
        "rust_root_doctests=run",
        "rust_root_docs=run",
        "rust_root_doctests_known=false",
    ] {
        assert!(outputs.lines().any(|output| output == line), "{outputs}");
    }
}

const MODULE_FEATURE_MANIFEST: &str =
    "[package]\nname = \"app\"\nedition = \"2024\"\n\n[workspace]\n\n[features]\nalternate = []\n";
const DOCUMENTED_INPUT: &str = "#[doc = \"```rust\\nassert!(true);\\n```\"]\n\
                                pub const DATA: &str = include_str!(\"../../README.md\");\n";

fn assert_excluded_module(library: &str, excluded: &str, files: &[(&str, &str)]) {
    let repo = module_repo(library, excluded, files);
    assert_root_doctests_known(&repo, true);
    assert_input_owned_by_app(&repo, "README.md");
}

fn assert_input_owned_by_app(repo: &Repo, path: &str) {
    assert_input_key_owned_by_app(repo, &input_path(path));
}

fn assert_input_key_owned_by_app(repo: &Repo, input: &InputKey) {
    assert_eq!(
        input_key_owners(repo, input),
        Some(
            [InputOwner::at(
                PackageName::from_static("app"),
                RepoPath::from_static("Cargo.toml"),
            )]
            .into()
        ),
        "{input:?}"
    );
}

fn module_repo(library: &str, excluded: &str, files: &[(&str, &str)]) -> Repo {
    let repo = Repo::new("retained-excluded-module");
    repo.write_all(&[
        ("mise.toml", "[tools]\nrust = \"1.99.1\"\n"),
        (
            "Cargo.toml",
            "[package]\nname = \"app\"\nedition = \"2024\"\n\n[workspace]\n",
        ),
        ("Cargo.lock", "version = 4\n"),
        ("src/lib.rs", library),
        ("README.md", "embedded text"),
        (
            ".velnor/rust-ci.toml",
            &format!("exclude = [{excluded:?}]\n"),
        ),
    ]);
    repo.write_all(files);
    repo
}

fn input_path(path: &str) -> InputKey {
    InputKey::at(path).unwrap_or_else(|| unreachable!())
}

fn input_key_owners(repo: &Repo, input: &InputKey) -> Option<BTreeSet<InputOwner>> {
    let checkout =
        velnor_gen::io::read_recorded_checkout(repo.root()).unwrap_or_else(|e| unreachable!("{e}"));
    let facts = velnor_rust::detect(&checkout.view).unwrap_or_else(|e| unreachable!("{e}"));
    facts.compile_inputs.get(input).cloned()
}

fn root_plan_outputs(repo: &Repo) -> String {
    let output = plan_command(repo)
        .args(["plan", "--changed", "rust-toolchain.toml"])
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap_or_else(|e| unreachable!("{e}"))
}

fn assert_root_doctests_known(repo: &Repo, expected: bool) {
    let outputs = root_plan_outputs(repo);
    let expected = format!("rust_root_doctests_known={expected}");
    assert!(outputs.lines().any(|line| line == expected), "{outputs}");
}
