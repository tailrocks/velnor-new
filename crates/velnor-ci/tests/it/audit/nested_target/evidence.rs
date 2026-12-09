// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::os::unix::fs::symlink;

use super::{NESTED_TARGET, REGISTRY, TRIPLE, absolute, lock, prepared, refused_by_build_or_audit};
use crate::io::Repo;

use super::super::unit;

const PROJECT: &str = "schemalane-macros";

fn dep_info(repo: &Repo, text: &str) -> String {
    let path = format!("{NESTED_TARGET}/{TRIPLE}/debug/deps/evidence-f00000000000000a.d");
    unit(repo, &path, text);
    path
}

fn replaced_by_link(repo: &Repo, relative: &str, content: &str) -> String {
    let path = format!("{NESTED_TARGET}/{PROJECT}/{relative}");
    unit(repo, &format!("elsewhere/{relative}"), content);
    let link = repo.root().join(&path);
    fs::remove_file(&link).unwrap_or_else(|error| unreachable!("{error}"));
    symlink(repo.root().join("elsewhere").join(relative), &link)
        .unwrap_or_else(|error| unreachable!("{error}"));
    path
}

#[test]
fn an_empty_nested_compiler_dep_info_is_refused() {
    let repo = prepared();
    let file = dep_info(&repo, "");

    refused_by_build_or_audit(&repo, &file);
}

#[test]
fn a_nested_dep_info_that_names_no_root_source_is_refused() {
    let sources = |repo: &Repo| {
        format!(
            "x.d: {} {}\n",
            absolute(repo, "rust/lib/Cargo.toml"),
            absolute(repo, "rust/lib/src/lib.rs")
        )
    };
    for text in ["x.d:\n".to_owned(), "# env-dep:X=1\n".to_owned()] {
        let repo = prepared();
        let file = dep_info(&repo, &text);

        refused_by_build_or_audit(&repo, &file);
    }
    let repo = prepared();
    let file = dep_info(&repo, &sources(&repo));

    refused_by_build_or_audit(&repo, &file);
}

#[test]
fn a_nested_dep_info_whose_root_source_is_missing_is_refused() {
    let repo = prepared();
    let file = dep_info(
        &repo,
        &format!("x.d: {}\n", absolute(&repo, "rust/lib/src/gone.rs")),
    );

    refused_by_build_or_audit(&repo, &file);
}

#[test]
fn an_empty_nested_build_output_is_refused() {
    let repo = prepared();
    let output = format!("{NESTED_TARGET}/debug/build/lib/f00000000000000a/run/stdout");
    unit(&repo, &output, "");

    refused_by_build_or_audit(&repo, &output);
}

#[test]
fn a_symlinked_nested_project_lock_is_refused() {
    let repo = prepared();
    let link = replaced_by_link(&repo, "Cargo.lock", &lock(&[("proc-macro2", REGISTRY)]));

    refused_by_build_or_audit(&repo, &link);
}

#[test]
fn a_symlinked_nested_project_manifest_is_refused() {
    let repo = prepared();
    let link = replaced_by_link(
        &repo,
        "Cargo.toml",
        "[package]\nname = \"schemalane-macros-tests\"\n",
    );

    refused_by_build_or_audit(&repo, &link);
}
