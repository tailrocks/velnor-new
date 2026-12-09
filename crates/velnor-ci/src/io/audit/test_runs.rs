// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};

use crate::telemetry::Invocation;

pub(super) fn target_directories(invocations: Option<&[Invocation]>) -> Vec<PathBuf> {
    invocations
        .unwrap_or_default()
        .iter()
        .filter(|invocation| runs_tests(&invocation.argv))
        .map(|invocation| {
            let target = invocation
                .target_directory
                .as_ref()
                .map_or_else(|| Path::new(&invocation.root).join("target"), PathBuf::from);
            std::fs::canonicalize(&target).unwrap_or(target)
        })
        .collect()
}

pub(in crate::io) fn runs_tests(argv: &[String]) -> bool {
    let Some((program, rest)) = argv.split_first() else {
        return false;
    };
    let program = Path::new(program)
        .file_name()
        .and_then(|name| name.to_str());
    let words: Vec<&str> = rest.iter().map(String::as_str).collect();
    let Some(at) = super::build::invocation::subcommand(&words) else {
        return false;
    };
    matches!(
        (program, words[at], words.get(at + 1).copied()),
        (Some("cargo"), "test", _) | (Some("cargo" | "cargo-nextest"), "nextest", Some("run"))
    )
}
