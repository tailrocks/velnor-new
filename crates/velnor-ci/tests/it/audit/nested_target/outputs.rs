// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::os::unix::fs::symlink;

use super::{
    NESTED_TARGET, absolute, audit_recorded, prepared, record_test_run, refused,
    refused_by_build_or_audit,
};
use crate::io::Repo;

use super::super::unit;

const SCRIPT: &str = "debug/build/lib/f00000000000000b/out/build_script_build-f00000000000000b.d";
const OUTPUT: &str = "debug/build/lib/f00000000000000a/run/stdout";

fn compiled_script(repo: &Repo) -> String {
    let path = format!("{NESTED_TARGET}/{SCRIPT}");
    unit(repo, "elsewhere/build.rs", "fn main() {}\n");
    unit(
        repo,
        &path,
        &format!("x.d: {}\n", absolute(repo, "elsewhere/build.rs")),
    );
    path
}

fn output_path() -> String {
    format!("{NESTED_TARGET}/{OUTPUT}")
}

#[test]
fn a_nested_build_script_with_its_regular_output_is_accepted() {
    let repo = prepared();
    compiled_script(&repo);
    unit(&repo, &output_path(), "cargo:rerun-if-env-changed=X\n");
    record_test_run(&repo);

    let output = audit_recorded(&repo);
    assert!(output.status.success(), "{output:?}");
}

#[test]
fn a_nested_build_script_whose_output_was_deleted_is_refused() {
    let repo = prepared();
    let script = compiled_script(&repo);

    refused_by_build_or_audit(&repo, &script);
}

#[test]
fn a_nested_build_script_whose_output_is_a_symlink_is_refused() {
    let repo = prepared();
    compiled_script(&repo);
    unit(&repo, "elsewhere/stdout", "cargo:rerun-if-env-changed=X\n");
    let output = output_path();
    let link = repo.root().join(&output);
    std::fs::create_dir_all(link.parent().unwrap_or_else(|| unreachable!()))
        .unwrap_or_else(|error| unreachable!("{error}"));
    symlink(repo.root().join("elsewhere/stdout"), &link)
        .unwrap_or_else(|error| unreachable!("{error}"));
    record_test_run(&repo);

    refused(&repo, &output);
}
