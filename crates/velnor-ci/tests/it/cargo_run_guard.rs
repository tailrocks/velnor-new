// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::{Path, PathBuf};

const NON_BUILD_PROGRAMS: &[&str] = &[
    "git", "docker", "mise", "rustc", "mbx", "brew", "bash", "/bin/sh",
];

const NON_BUILD_FILES: &[(&str, &str)] = &[
    ("io/image_deploy/sysroot.rs", "runs dpkg-deb"),
    ("io/fetch_toolchain.rs", "runs rustup"),
    ("io/checks/git.rs", "runs git"),
    ("io/release_macho.rs", "runs uname, sysctl and otool"),
    ("io/image_candidate/docker.rs", "runs docker"),
    ("io/image_candidate/publish/gh.rs", "runs gh"),
    ("io/early_list_dir.rs", "runs a shell probe"),
    ("io/unit_platforms.rs", "runs rustc"),
    ("io/setup.rs", "runs mise and rustc tool probes"),
    ("tools_home.rs", "runs a file copy"),
    (
        "io/crates_mirror_mise.rs",
        "runs mise and the mirror shim, which export CARGO on purpose",
    ),
    (
        "io/crates_mirror_dispatch.rs",
        "runs the mirror wrapper and rustup, which export CARGO on purpose",
    ),
    (
        "io/fetch_run.rs",
        "runs cargo fetch with the explicit environment of the crates mirror",
    ),
    ("io/homebrew.rs", "runs git, mise, and brew with env_clear"),
];

fn sources(directory: &Path, found: &mut Vec<PathBuf>) {
    let entries = fs::read_dir(directory).unwrap_or_else(|e| unreachable!("{directory:?}: {e}"));
    for entry in entries {
        let path = entry.unwrap_or_else(|e| unreachable!("{e}")).path();
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if path.is_dir() {
            if name != "tests" {
                sources(&path, found);
            }
        } else if Path::new(name)
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("rs"))
            && name != "tests.rs"
        {
            found.push(path);
        }
    }
}

fn program(text: &str, at: usize) -> Option<&str> {
    let rest = text[at..].trim_start();
    let literal = rest.strip_prefix('"')?;
    literal.split('"').next()
}

#[test]
fn every_spawn_of_a_build_tool_leaves_cargo_run() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    sources(&root, &mut files);
    let mut unguarded = Vec::new();
    for file in files {
        let relative = file
            .strip_prefix(&root)
            .unwrap_or_else(|e| unreachable!("{e}"))
            .to_string_lossy()
            .into_owned();
        let text = fs::read_to_string(&file).unwrap_or_else(|e| unreachable!("{e}"));
        let exempt = NON_BUILD_FILES.iter().any(|(path, _)| *path == relative);
        let guarded = text.contains("cargo_run::");
        for (at, _) in text.match_indices("Command::new(") {
            let start = at + "Command::new(".len();
            let tool = program(&text, start).is_some_and(|name| NON_BUILD_PROGRAMS.contains(&name));
            if !tool && !exempt && !guarded {
                let line = text[..at].matches('\n').count() + 1;
                unguarded.push(format!("{relative}:{line}"));
            }
        }
    }
    assert!(
        unguarded.is_empty(),
        "these spawns skip crate::cargo_run::leave_cargo_run, so `cargo run` leaks its CARGO into them; call it, or list the file in NON_BUILD_FILES with the reason: {unguarded:?}"
    );
}
