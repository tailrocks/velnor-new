// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::rules::Value;
use velnor_model::{BUILD_TESTS_STEP, FilterRef, RepoPath, TEST_STEP};

pub(crate) fn nextest_build(format: &str, path: &str) -> (String, String, Vec<(String, Value)>) {
    (
        BUILD_TESTS_STEP.into(),
        format!(
            "cargo-nextest nextest run{path} --workspace --locked{format} --ignore-default-filter --no-run"
        ),
        vec![],
    )
}

pub(crate) fn nextest_run(
    scope: &str,
    filter: &FilterRef,
    (ci_profile, ci_default_filter): (bool, bool),
    no_tests: &str,
    path: &str,
) -> (String, String, Vec<(String, Value)>) {
    let profile = if ci_profile { " --profile ci" } else { "" };
    // V7: `[profile.ci]` with a `default-filter` is honored; the filter only applies to
    // the `ci` profile, so every other profile still ignores it.
    let ignore = if ci_profile && ci_default_filter {
        ""
    } else {
        " --ignore-default-filter"
    };
    (
        TEST_STEP.into(),
        format!(
            "cargo-nextest nextest run{path} {scope}{profile} --no-fail-fast{ignore} --status-level pass -E \"{}\" --no-tests={no_tests}",
            nextest_filter(filter)
        ),
        vec![],
    )
}

pub(crate) fn archive_scope(
    file: &RepoPath,
    threads: Option<u16>,
    partition: Option<(u16, u16)>,
) -> String {
    let threads = threads.map_or_else(String::new, |count| format!(" --test-threads {count}"));
    let partition = partition.map_or_else(String::new, |(index, count)| {
        format!(" --partition hash:{index}/{count}")
    });
    format!(
        "--archive-file '{}' --extract-to . --extract-overwrite --workspace-remap .{threads}{partition}",
        file.as_str().replace('\'', "'\\''")
    )
}

fn nextest_filter(filter: &FilterRef) -> String {
    match filter {
        FilterRef::All => "$TEST_FILTER".to_owned(),
        FilterRef::AllExcept(binaries) => without_binaries("($TEST_FILTER)".to_owned(), binaries),
        FilterRef::Expr { expr, except } => crate::cargo_features::expr(expr, except),
        FilterRef::Excluding { base, lanes } => {
            lanes.iter().fold(nextest_filter(base), |text, lane| {
                format!("({text}) and not ({lane})")
            })
        }
        FilterRef::Group {
            include,
            exclude,
            except,
        } => {
            let selected = include
                .iter()
                .fold("($TEST_FILTER)".to_owned(), |text, expr| {
                    format!("({text} and ({expr}))")
                });
            let owned = exclude
                .iter()
                .fold(selected, |text, expr| format!("({text} and not ({expr}))"));
            without_binaries(owned, except)
        }
    }
}

pub(crate) fn without_binaries(base: String, binaries: &[String]) -> String {
    binaries
        .iter()
        .fold(base, |text, id| format!("{text} - binary_id(={id})"))
}
