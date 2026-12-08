// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use crate::plan_diff_forced_repo::{Package, Planned, commit, planned, request};
use crate::plan_diff_repo::git;
use crate::support::fresh_dir;

const BENIGN_BUILD: &str = "fn main() {}\n";
const UNBOUNDED_READ: &str = "use std::path::Path;\nfn read() -> Option<String> {\n    let root = Path::new(env!(\"CARGO_MANIFEST_DIR\")).parent()?;\n    std::fs::read_to_string(root.join(\"notes\")).ok()\n}\n";
const JOINED_READ: &str = "use std::path::Path;\nfn read() -> String {\n    let path = Path::new(env!(\"CARGO_MANIFEST_DIR\")).join(\"../other/data.txt\");\n    std::fs::read_to_string(path).unwrap_or_default()\n}\n";
const ROOTED_READ: &str = "use std::path::Path;\nfn read() -> String {\n    let root = Path::new(env!(\"CARGO_MANIFEST_DIR\")).join(\"../..\");\n    std::fs::read_to_string(root.join(\"shared/config.toml\")).unwrap_or_default()\n}\n";
const WALK: &str = "use std::path::Path;\nfn walk() -> usize {\n    let root = Path::new(env!(\"CARGO_MANIFEST_DIR\")).join(\"../..\");\n    std::fs::read_dir(root).map(|entries| entries.count()).unwrap_or(0)\n}\n";
const CHAIN: &str = "use std::path::{Path, PathBuf};\nfn root() -> Option<PathBuf> {\n    let manifest = PathBuf::from(env!(\"CARGO_MANIFEST_DIR\"));\n    manifest.parent().and_then(Path::parent).map(Path::to_path_buf)\n}\n";
const COMPARED: &str = "fn dots(parts: &[&str]) -> usize {\n    let own = env!(\"CARGO_MANIFEST_DIR\");\n    parts.iter().filter(|part| **part == \"..\").count() + own.len()\n}\n";
const PARENT_DIR: &str = "use std::path::Path;\nfn crates() -> usize {\n    let dir = Path::new(env!(\"CARGO_MANIFEST_DIR\")).join(\"..\");\n    std::fs::read_dir(dir).map(|entries| entries.count()).unwrap_or(0)\n}\n";
const READ_DIR: &str = "fn list() -> usize {\n    std::fs::read_dir(\"../other\").map(|entries| entries.count()).unwrap_or(0)\n}\n";
const PATH_READ: &str = "const DATA: &str = include_str!(\"../../other/data.txt\");\n";

const CONFIG: &str = r#"[stacks]
ignore = []

[stacks.rust]
non_inputs = ["docs/**"]

[[stacks.rust.inputs]]
globs = ["crates/sealed/**"]
packages = ["sealed"]
complete = true

[[stacks.rust.inputs]]
globs = ["crates/sealed-reader/**"]
packages = ["sealed-reader"]
complete = true

[[stacks.rust.inputs]]
globs = ["crates/strict/**"]
packages = ["strict"]
complete = true

[[stacks.rust.inputs]]
globs = ["crates/listed/**", "crates/other/data.txt"]
packages = ["listed"]
complete = true

[[stacks.rust.inputs]]
globs = ["crates/joined/**"]
packages = ["joined"]
complete = true

[[stacks.rust.inputs]]
globs = ["crates/joined-listed/**", "crates/other/data.txt"]
packages = ["joined-listed"]
complete = true

[[stacks.rust.inputs]]
globs = ["crates/rooted/**"]
packages = ["rooted"]
complete = true

[[stacks.rust.inputs]]
globs = ["crates/rooted-listed/**", "shared/config.toml"]
packages = ["rooted-listed"]
complete = true
walks = ["."]

[[stacks.rust.inputs]]
globs = ["crates"]
packages = ["named-base"]
complete = true

[[stacks.rust.inputs]]
globs = ["crates/**"]
packages = ["tree-base"]
complete = true

[[stacks.rust.inputs]]
globs = ["crates**"]
packages = ["glued-base"]
complete = true

[[stacks.rust.inputs]]
globs = ["/**"]
packages = ["slash-base"]
complete = true

[[stacks.rust.inputs]]
globs = ["crates/other"]
packages = ["dir-named"]
complete = true

[[stacks.rust.inputs]]
globs = ["crates/other/**"]
packages = ["dir-tree"]
complete = true

[[stacks.rust.inputs]]
globs = ["crates/outside-build/**"]
packages = ["outside-build"]
complete = true

[[stacks.rust.inputs]]
globs = ["crates/custom-build/**"]
packages = ["custom-build"]
complete = true

[[stacks.rust.inputs]]
globs = ["crates/walker/**"]
packages = ["walker"]
complete = true

[[stacks.rust.inputs]]
globs = ["crates/walker-declared/**"]
packages = ["walker-declared"]
complete = true
walks = ["."]

[[stacks.rust.inputs]]
globs = ["crates/chain/**"]
packages = ["chain"]
complete = true

[[stacks.rust.inputs]]
globs = ["crates/chain-declared/**"]
packages = ["chain-declared"]
complete = true
walks = ["."]

[[stacks.rust.inputs]]
globs = ["crates/compared/**"]
packages = ["compared"]
complete = true

[[stacks.rust.inputs]]
globs = ["crates/path-owner/**"]
packages = ["path-owner"]
complete = true

[[stacks.rust.inputs]]
globs = ["crates/path-payload/**"]
packages = ["path-payload"]
complete = true
"#;

const NAMES: [&str; 27] = [
    "leaf",
    "other",
    "sealed",
    "sealed-reader",
    "bare-build",
    "loose",
    "strict",
    "listed",
    "joined",
    "joined-listed",
    "rooted",
    "rooted-listed",
    "walker",
    "walker-declared",
    "chain",
    "chain-declared",
    "compared",
    "named-base",
    "tree-base",
    "glued-base",
    "outside-build",
    "custom-build",
    "slash-base",
    "dir-named",
    "dir-tree",
    "path-owner",
    "path-payload",
];

fn files() -> BTreeMap<String, String> {
    let mut files = BTreeMap::new();
    let members: Vec<String> = NAMES.iter().map(|n| format!("\"crates/{n}\"")).collect();
    files.insert(
        "Cargo.toml".to_owned(),
        format!(
            "[workspace]\nmembers = [{}]\nresolver = \"3\"\n",
            members.join(", ")
        ),
    );
    files.insert(".velnor/config.toml".to_owned(), CONFIG.to_owned());
    for name in NAMES {
        files.insert(
            format!("crates/{name}/Cargo.toml"),
            format!("[package]\nname = \"{name}\"\nversion = \"0.0.0\"\nedition = \"2024\"\n"),
        );
        files.insert(
            format!("crates/{name}/src/lib.rs"),
            "pub fn f() {}\n".to_owned(),
        );
    }
    files.insert("crates/other/data.txt".to_owned(), "data\n".to_owned());
    files.insert(
        "crates/outside-build/Cargo.toml".to_owned(),
        "[package]\nname = \"outside-build\"\nversion = \"0.0.0\"\nedition = \"2024\"\nbuild = \"../build-support/build.rs\"\n".to_owned(),
    );
    files.insert(
        "crates/custom-build/Cargo.toml".to_owned(),
        "[package]\nname = \"custom-build\"\nversion = \"0.0.0\"\nedition = \"2024\"\nbuild = \"build-support/entry\"\n".to_owned(),
    );
    files.insert(
        "crates/custom-build/build-support/entry".to_owned(),
        BENIGN_BUILD.to_owned(),
    );
    files.insert(
        "crates/build-support/build.rs".to_owned(),
        BENIGN_BUILD.to_owned(),
    );
    files.insert(
        "crates/sealed/build.rs".to_owned(),
        UNBOUNDED_READ.to_owned(),
    );
    files.insert(
        "crates/bare-build/build.rs".to_owned(),
        BENIGN_BUILD.to_owned(),
    );
    files.insert(
        "crates/loose/tests/t.rs".to_owned(),
        UNBOUNDED_READ.to_owned(),
    );
    files.insert(
        "crates/sealed-reader/tests/t.rs".to_owned(),
        UNBOUNDED_READ.to_owned(),
    );
    files.insert("crates/strict/tests/t.rs".to_owned(), PATH_READ.to_owned());
    files.insert("crates/listed/tests/t.rs".to_owned(), PATH_READ.to_owned());
    files.insert("shared/config.toml".to_owned(), "key = 1\n".to_owned());
    for (name, text) in [
        ("walker", WALK),
        ("walker-declared", WALK),
        ("chain", CHAIN),
        ("chain-declared", CHAIN),
        ("compared", COMPARED),
        ("named-base", PARENT_DIR),
        ("tree-base", PARENT_DIR),
        ("glued-base", PARENT_DIR),
        ("slash-base", PARENT_DIR),
        ("dir-named", READ_DIR),
        ("dir-tree", READ_DIR),
        ("joined", JOINED_READ),
        ("joined-listed", JOINED_READ),
        ("rooted", ROOTED_READ),
        ("rooted-listed", ROOTED_READ),
    ] {
        files.insert(format!("crates/{name}/tests/t.rs"), text.to_owned());
    }
    files.insert(
        "crates/path-owner/src/lib.rs".to_owned(),
        "#[path = \"../../path-payload/src/bridge.rs\"]\nmod bridge;\n".to_owned(),
    );
    files.insert(
        "crates/path-payload/src/bridge.rs".to_owned(),
        "pub const VALUE: &str = include_str!(\"payload.txt\");\n".to_owned(),
    );
    files.insert(
        "crates/path-payload/src/payload.txt".to_owned(),
        "initial payload\n".to_owned(),
    );
    files
}

fn packages() -> Vec<Package> {
    NAMES
        .iter()
        .map(|name| Package {
            name: (*name).to_owned(),
            dir: format!("crates/{name}"),
        })
        .collect()
}

fn plan_after_changing(name: &str, changed: &str) -> Planned {
    let repo = fresh_dir("velnor-ci-forced", name);
    git(&repo, &["init", "-q", "-b", "main"]);
    for (path, text) in files() {
        let file = repo.join(&path);
        fs::create_dir_all(file.parent().unwrap_or(Path::new(".")))
            .unwrap_or_else(|e| unreachable!("{e}"));
        fs::write(file, text).unwrap_or_else(|e| unreachable!("{e}"));
    }
    git(&repo, &["add", "-A"]);
    let base = commit(&repo, "base");
    fs::write(repo.join(changed), "changed\n").unwrap_or_else(|e| unreachable!("{e}"));
    git(&repo, &["add", "-A"]);
    let head = commit(&repo, "change");
    planned(&repo, &request(&packages(), &base, &head))
}

#[test]
fn a_build_script_forces_its_package_unless_a_complete_rule_covers_its_reads() {
    let planned = plan_after_changing("build-script", "crates/leaf/src/lib.rs");
    assert!(planned.skips("sealed"), "{}", planned.stderr);
    assert!(!planned.skips("bare-build"), "{}", planned.stderr);
    assert!(!planned.skips("leaf"));
}

#[test]
fn an_unbounded_read_forces_its_package_unless_a_complete_rule_declares_it() {
    let planned = plan_after_changing("unbounded", "crates/leaf/src/lib.rs");
    assert!(planned.skips("sealed-reader"), "{}", planned.stderr);
    assert!(!planned.skips("loose"), "{}", planned.stderr);
}

#[test]
fn a_complete_rule_covers_only_the_literal_paths_it_lists() {
    let planned = plan_after_changing("literal-path", "crates/leaf/src/lib.rs");
    assert!(planned.skips("listed"), "{}", planned.stderr);
    assert!(!planned.skips("strict"), "{}", planned.stderr);
}

#[test]
fn a_change_to_a_listed_literal_path_selects_the_package_that_lists_it() {
    let planned = plan_after_changing("listed-change", "crates/other/data.txt");
    assert!(!planned.skips("listed"), "{}", planned.stderr);
    assert!(!planned.skips("strict"), "{}", planned.stderr);
    assert!(!planned.skips("other"), "{}", planned.stderr);
    assert!(planned.skips("leaf"), "{}", planned.stderr);
}

#[test]
fn a_manifest_dir_join_with_a_literal_is_a_read_the_complete_rule_must_list() {
    let planned = plan_after_changing("joined-literal", "crates/leaf/src/lib.rs");
    assert!(planned.skips("joined-listed"), "{}", planned.stderr);
    assert!(!planned.skips("joined"), "{}", planned.stderr);
    assert!(planned.skips("rooted-listed"), "{}", planned.stderr);
    assert!(!planned.skips("rooted"), "{}", planned.stderr);
}

#[test]
fn a_change_to_a_file_a_joined_literal_names_selects_the_package_that_lists_it() {
    let planned = plan_after_changing("joined-change", "shared/config.toml");
    assert!(!planned.skips("rooted-listed"), "{}", planned.stderr);
    assert!(planned.skips("joined-listed"), "{}", planned.stderr);
}

#[test]
fn a_repository_walk_forces_its_package_unless_a_rule_declares_the_base() {
    let planned = plan_after_changing("walk", "crates/leaf/src/lib.rs");
    assert!(planned.skips("walker-declared"), "{}", planned.stderr);
    assert!(!planned.skips("walker"), "{}", planned.stderr);
    assert!(planned.skips("chain-declared"), "{}", planned.stderr);
    assert!(!planned.skips("chain"), "{}", planned.stderr);
}

#[test]
fn a_literal_that_is_only_compared_with_dots_is_not_a_walk() {
    let planned = plan_after_changing("compared", "crates/leaf/src/lib.rs");
    assert!(planned.skips("compared"), "{}", planned.stderr);
}

#[test]
fn a_rule_naming_the_walked_directory_without_its_subtree_does_not_cover_the_walk() {
    let planned = plan_after_changing("named-base", "shared/config.toml");
    assert!(planned.skips("tree-base"), "{}", planned.stderr);
    assert!(!planned.skips("named-base"), "{}", planned.stderr);
    assert!(!planned.skips("glued-base"), "{}", planned.stderr);
    assert!(!planned.skips("slash-base"), "{}", planned.stderr);
    assert!(!planned.skips("dir-named"), "{}", planned.stderr);
    assert!(planned.skips("dir-tree"), "{}", planned.stderr);
}

#[test]
fn a_custom_build_script_keeps_its_package_forced_under_a_complete_rule() {
    let planned = plan_after_changing("outside-build", "crates/leaf/src/lib.rs");
    assert!(!planned.skips("outside-build"), "{}", planned.stderr);
    assert!(!planned.skips("custom-build"), "{}", planned.stderr);
    assert!(planned.skips("sealed"), "{}", planned.stderr);
}

#[test]
fn changing_a_path_module_payload_selects_its_original_member() {
    let planned = plan_after_changing(
        "path-module-payload",
        "crates/path-payload/src/payload.txt",
    );
    assert!(!planned.skips("path-owner"), "{}", planned.stderr);
    assert!(!planned.skips("path-payload"), "{}", planned.stderr);
    assert!(planned.skips("leaf"), "{}", planned.stderr);
    assert!(planned.stderr.is_empty(), "{}", planned.stderr);
}

#[test]
fn deleting_a_file_a_package_reads_does_not_skip_the_package() {
    let repo = fresh_dir("velnor-ci-forced", "deleted");
    git(&repo, &["init", "-q", "-b", "main"]);
    for (path, text) in files() {
        let file = repo.join(&path);
        fs::create_dir_all(file.parent().unwrap_or(Path::new(".")))
            .unwrap_or_else(|e| unreachable!("{e}"));
        fs::write(file, text).unwrap_or_else(|e| unreachable!("{e}"));
    }
    git(&repo, &["add", "-A"]);
    let base = commit(&repo, "base");
    git(&repo, &["rm", "-q", "crates/other/data.txt"]);
    let head = commit(&repo, "delete");
    let planned = planned(&repo, &request(&packages(), &base, &head));
    assert!(!planned.skips("joined"), "{}", planned.stderr);
    assert!(!planned.skips("strict"), "{}", planned.stderr);
    assert!(planned.skips("leaf"), "{}", planned.stderr);
}
