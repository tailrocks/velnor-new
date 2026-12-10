// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::process::{Command, Output};

use crate::io::Repo;

const RECORD: &str = "printf '%s' \"${CARGO-unset}\" > \"$SEEN\"\n";
const EMPTY_LIST: &str = "printf '%s\\n' '{\"test-count\":0,\"rust-suites\":{}}'\n";

struct EntryPoint {
    name: &'static str,
    tool: &'static str,
    body: &'static str,
    arguments: &'static [&'static str],
}

const ENTRY_POINTS: &[EntryPoint] = &[
    EntryPoint {
        name: "lane-guard",
        tool: "cargo-nextest",
        body: EMPTY_LIST,
        arguments: &[
            "lane-guard",
            "--features",
            "test-support",
            "--filter",
            "test(~x)",
        ],
    },
    EntryPoint {
        name: "run",
        tool: "cargo",
        body: "",
        arguments: &["run", "--", "cargo", "build"],
    },
];

struct Case {
    name: &'static str,
    cargo: Option<&'static str>,
    started_by_cargo_run: bool,
    seen: &'static str,
}

const CASES: &[Case] = &[
    Case {
        name: "cargo run drops its toolchain cargo",
        cargo: Some("/x/cargo"),
        started_by_cargo_run: true,
        seen: "unset",
    },
    Case {
        name: "the CI wrapper is kept",
        cargo: Some("/x/wrapper"),
        started_by_cargo_run: false,
        seen: "/x/wrapper",
    },
    Case {
        name: "cargo run without CARGO leaves it unset",
        cargo: None,
        started_by_cargo_run: true,
        seen: "unset",
    },
];

fn execute(entry: &EntryPoint, case: &Case, repo: &Repo) -> Output {
    let bin = repo.root().join("bin");
    let script = format!("#!/bin/sh\n{RECORD}{}", entry.body);
    repo.write_unstaged(&format!("bin/{}", entry.tool), &script);
    repo.make_executable(&format!("bin/{}", entry.tool));
    let mut command = Command::new(env!("CARGO_BIN_EXE_velnor-ci"));
    command
        .args(entry.arguments)
        .current_dir(repo.root())
        .env_clear()
        .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
        .env("HOME", repo.root())
        .env("RUNNER_TEMP", repo.root())
        .env("SEEN", repo.root().join("seen"));
    if let Some(cargo) = case.cargo {
        command.env("CARGO", cargo);
    }
    if case.started_by_cargo_run {
        command.env("CARGO_PKG_NAME", "velnor-ci");
    }
    command.output().unwrap_or_else(|e| unreachable!("{e}"))
}

#[test]
fn lane_guard_drops_the_cargo_of_cargo_run_and_keeps_the_ci_wrapper() {
    let mut failures = Vec::new();
    for entry in ENTRY_POINTS {
        for case in CASES {
            let label = format!("{} / {}", entry.name, case.name);
            let repo = Repo::new(&format!("cargo-env-{}", entry.name));
            let output = execute(entry, case, &repo);
            let Ok(seen) = fs::read_to_string(repo.root().join("seen")) else {
                failures.push(format!("{label}: the fake never ran: {output:?}"));
                continue;
            };
            if !output.status.success() {
                failures.push(format!("{label}: {output:?}"));
            } else if seen != case.seen {
                failures.push(format!("{label}: the fake saw CARGO={seen}"));
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}
