// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;

use crate::homebrew_update::cli_server::{Routes, add_world};
use crate::homebrew_update::world::{World, platforms};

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
