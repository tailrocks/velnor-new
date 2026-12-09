// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};

use crate::telemetry::Invocation;

/// The canonical target directories that a recorded `cargo test`, `cargo nextest run` or
/// `cargo-nextest nextest run` of this job built into. Only a test run can spawn a nested
/// Cargo, so only a target directory in this set may exempt a declared nested target root.
/// An absent target directory means Cargo's default, `<record root>/target`.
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
    let mut words = argv.iter().map(String::as_str);
    let program = words
        .next()
        .and_then(|program| Path::new(program).file_name())
        .and_then(|name| name.to_str());
    let mut words = words.filter(|word| !word.starts_with('+'));
    matches!(
        (program, words.next(), words.next()),
        (Some("cargo"), Some("test"), _)
            | (
                Some("cargo" | "cargo-nextest"),
                Some("nextest"),
                Some("run")
            )
    )
}
