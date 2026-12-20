// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;

use super::{own_units, unit, workspace_below_the_root};
use crate::io::Repo;

pub(super) const TARGET: &str = "rust/target/debug";
pub(super) const APP_DEPS: &str = "rust/target/debug/deps/app-f000000000000001.d";
pub(super) const LIB_DEPS: &str = "rust/target/debug/deps/lib-f000000000000005.d";
pub(super) const LIB_OUTPUT: &str = "rust/target/debug/build/lib-f000000000000008";
const APP_OUTPUT: &str = "rust/target/debug/build/app-f000000000000004/output";
pub(super) const SOMEWHERE: &str = "/velnor-test-elsewhere";

pub(super) struct Fixture {
    repo: Repo,
    alias: Repo,
}

impl std::ops::Deref for Fixture {
    type Target = Repo;

    fn deref(&self) -> &Repo {
        &self.repo
    }
}

impl Fixture {
    pub(super) fn lib_output(&self, leaf: &str) -> String {
        format!("{}/repo/{LIB_OUTPUT}/{leaf}", self.alias.root().display())
    }
}

pub(super) fn units() -> Fixture {
    let repo = workspace_below_the_root();
    own_units(&repo, TARGET, &[]);
    unit(&repo, APP_OUTPUT, "cargo:rerun-if-changed=build.rs\n");
    super::inventory::build(&repo, APP_OUTPUT, None);
    unit(
        &repo,
        &format!("{TARGET}/.fingerprint/lib-f000000000000005/lib-lib.json"),
        "{\"deps\":[[0,\"build_script_build\",false,1]]}",
    );
    unit(
        &repo,
        &format!("{TARGET}/.fingerprint/lib-f000000000000008/run-build-script-build-script-build"),
        "0100000000000000",
    );
    let alias = Repo::empty("alias");
    std::os::unix::fs::symlink(repo.root(), alias.root().join("repo"))
        .unwrap_or_else(|e| unreachable!("{e}"));
    Fixture { repo, alias }
}

pub(super) fn recorded(repo: &Repo, root_output: &str) {
    unit(repo, &format!("{LIB_OUTPUT}/root-output"), root_output);
}

fn fake_script(repo: &Repo, name: &str, body: &str) -> std::path::PathBuf {
    let script = repo.root().join(name);
    fs::write(&script, format!("#!/bin/sh\n{body}\n")).unwrap_or_else(|e| unreachable!("{e}"));
    fs::set_permissions(&script, std::os::unix::fs::PermissionsExt::from_mode(0o755))
        .unwrap_or_else(|e| unreachable!("{e}"));
    script
}

pub(super) fn fake_compiler(repo: &Repo, prints: &str) -> std::path::PathBuf {
    let targets = "printf 'x86_64-unknown-linux-gnu\\naarch64-unknown-linux-gnu\\n'";
    let body = format!("case \"$*\" in\n'--print target-list') {targets};;\n*) {prints};;\nesac");
    fake_script(repo, "compiler.sh", &body)
}

pub(super) fn fake_cargo(repo: &Repo, body: &str) -> std::path::PathBuf {
    fake_script(repo, "cargo.sh", body)
}

pub(super) fn fake_dependency_listing(repo: &Repo, body: &str) -> std::path::PathBuf {
    let workspace_query = format!(
        "case \" $* \" in\n*\" --no-deps \"*) unset CARGO; exec '{}' \"$@\";;\nesac",
        velnor_test_support::real_cargo_str()
    );
    fake_cargo(repo, &format!("{workspace_query}\n{body}"))
}
