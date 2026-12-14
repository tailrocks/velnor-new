// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use crate::homebrew_update::cli_server::{Routes, add_world};
use crate::homebrew_update::world::{World, platforms};
use crate::io::Repo;

pub(crate) const VELNOR_GEN_IDENTITY: &str = "name = \"velnor-gen\"\nsource = \"tailrocks/velnor-new\"\nsigner = \".github/workflows/release.yml\"\ntag = \"tools-v{{ version }}\"\nmanifest = \"crates/velnor-gen/Cargo.toml\"\ndepends_on = [\"zstd\", \"gh\"]\n";

pub(crate) fn with_packages(identity: &str, packages: &[&str]) -> String {
    let list: Vec<String> = packages.iter().map(|name| format!("\"{name}\"")).collect();
    identity.replacen(
        "depends_on",
        &format!("linux_packages = [{}]\ndepends_on", list.join(", ")),
        1,
    )
}

pub(crate) fn two_formula_config(taskrock: &str, velnor_gen: &str) -> String {
    format!(
        "schema = 1\nbot_app = \"acme-tap-bot\"\n\n[[formula]]\n{taskrock}\n[formula.platforms]\n{}\n[[formula]]\n{velnor_gen}\n[formula.platforms]\n{}",
        platforms("taskrock"),
        platforms("velnor-gen"),
    )
}

pub(super) fn routes(worlds: &[&World]) -> Routes {
    let mut routes = Routes::new();
    for world in worlds {
        add_world(&mut routes, world);
    }
    routes
}

pub(super) fn real_git() -> PathBuf {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .map(|directory| directory.join("git"))
        .find(|candidate| candidate.is_file())
        .unwrap_or_else(|| unreachable!("git is on PATH"))
}

pub(in crate::homebrew_verify) fn add_blob(repo: &Repo, path: &str, text: &str) {
    let mut hash = Command::new("git")
        .arg("-C")
        .arg(repo.root())
        .args(["hash-object", "-w", "--stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap_or_else(|e| unreachable!("{e}"));
    hash.stdin
        .take()
        .unwrap_or_else(|| unreachable!("stdin"))
        .write_all(text.as_bytes())
        .unwrap_or_else(|e| unreachable!("{e}"));
    let output = hash
        .wait_with_output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    let sha = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    repo.git(&[
        "update-index",
        "--add",
        "--cacheinfo",
        &format!("100644,{sha},{path}"),
    ]);
}

pub(in crate::homebrew_verify) fn gitlink(repo: &Repo, path: &str) {
    let head = Command::new("git")
        .arg("-C")
        .arg(repo.root())
        .args(["rev-parse", "HEAD"])
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    let sha = if head.status.success() {
        String::from_utf8_lossy(&head.stdout).trim().to_owned()
    } else {
        "0".repeat(40)
    };
    repo.git(&[
        "update-index",
        "--add",
        "--cacheinfo",
        &format!("160000,{sha},{path}"),
    ]);
}
