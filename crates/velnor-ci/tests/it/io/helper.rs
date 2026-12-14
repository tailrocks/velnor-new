// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use super::Repo;

pub(crate) fn read_repo_file(name: &str) -> String {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    fs::read_to_string(root.join(name)).unwrap_or_else(|e| unreachable!("{name}: {e}"))
}

pub(crate) fn run_helper_with_outputs(
    name: &str,
    args: &[&str],
    env: &[(&str, &str)],
) -> (Output, String) {
    let repo = Repo::empty(name);
    let outputs = repo.root().join("github-output");
    let output = Command::new(env!("CARGO_BIN_EXE_velnor-ci"))
        .current_dir(repo.root())
        .args(args)
        .env_clear()
        .env("GITHUB_OUTPUT", &outputs)
        .envs(env.iter().copied())
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    let written = fs::read_to_string(outputs).unwrap_or_default();
    (output, written)
}

pub(crate) fn run_public_sources(repo: &Repo, api: &str, env: &[(&str, &str)]) -> (Output, String) {
    let outputs = repo.root().join("github-output");
    let output = Command::new(env!("CARGO_BIN_EXE_velnor-ci"))
        .args(["cache", "public-sources", "--public-probe-api", api])
        .env("GITHUB_OUTPUT", &outputs)
        .env_remove("GITHUB_TOKEN")
        .envs(env.iter().copied())
        .current_dir(repo.root())
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    let written = fs::read_to_string(&outputs).unwrap_or_default();
    (output, written)
}
