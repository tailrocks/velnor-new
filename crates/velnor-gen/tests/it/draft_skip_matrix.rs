// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

//! Pins the rendered workflow for every draft-skip configuration, so a refactor
//! of how draft pull requests are skipped cannot change what CI runs without
//! showing up here. Each pin is an FNV-1a hash of the whole rendered workflow;
//! a mismatch prints the full workflow text.

use crate::facts::TestResult;
use crate::pr_ci::render;

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(FNV_OFFSET, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(FNV_PRIME)
    })
}

fn pinned(helper: &str, config: &str, expected: u64) -> TestResult {
    let text = render(helper, config)?;
    let actual = fnv1a(text.as_bytes());
    assert_eq!(
        actual, expected,
        "rendered workflow changed (actual hash {actual:#018x}):\n{text}"
    );
    Ok(())
}

#[test]
fn draft_skip_off_with_pr_ci_always_renders_the_pinned_workflow() -> TestResult {
    pinned("0.1.86", "shape = \"lint-test\"\n", PIN_OFF_ALWAYS)
}

#[test]
fn draft_skip_on_with_pr_ci_always_renders_the_pinned_workflow() -> TestResult {
    pinned(
        "0.1.86",
        "shape = \"lint-test\"\nskip_draft_pull_requests = true\n",
        PIN_ON_ALWAYS,
    )
}

#[test]
fn draft_skip_off_with_pr_ci_label_renders_the_pinned_workflow() -> TestResult {
    pinned(
        "0.1.125",
        "pr_ci = \"label\"\nshape = \"lint-test\"\n",
        PIN_OFF_LABEL,
    )
}

#[test]
fn draft_skip_on_with_pr_ci_label_is_refused() {
    let refused = render(
        "0.1.125",
        "pr_ci = \"label\"\nshape = \"lint-test\"\nskip_draft_pull_requests = true\n",
    );
    let error = match refused {
        Ok(text) => panic!("pr_ci = label with skip_draft must be refused:\n{text}"),
        Err(error) => error.to_string(),
    };
    assert!(
        error.contains("both decide what a draft pull request runs"),
        "{error}"
    );
}

const PIN_OFF_ALWAYS: u64 = 0x90cc_0ae2_8fe9_60ce;
const PIN_ON_ALWAYS: u64 = 0x18db_7299_7d5f_d424;
const PIN_OFF_LABEL: u64 = 0xa8ff_fbb1_be19_81f4;
