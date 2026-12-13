// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

pub const RUNNER_X64: &str = "ubuntu-26.04";
pub const RUNNER_ARM64: &str = "ubuntu-26.04-arm";
pub const REFUSED_FORK_RUNNER: &str = "velnor-refused-public-fork";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForkFallback {
    Hosted,
    Refused,
}

const PREFIX: &[u8] = b"ubuntu-";
const ALIAS: &[u8] = b"latest";
const ARM_SUFFIX: &[u8] = b"-arm";
const VERSION_LENGTH: usize = 5;

pub(crate) const fn refused(value: &[u8]) -> bool {
    if value.len() <= PREFIX.len() {
        return false;
    }
    let (head, rest) = value.split_at(PREFIX.len());
    if !equal_ignoring_case(head, PREFIX) {
        return false;
    }
    if equal_ignoring_case(rest, ALIAS) {
        return true;
    }
    hosted_version(rest)
        && !equal_ignoring_case(rest, RUNNER_X64.split_at(PREFIX.len()).1.as_bytes())
        && !equal_ignoring_case(rest, RUNNER_ARM64.split_at(PREFIX.len()).1.as_bytes())
}

const fn hosted_version(rest: &[u8]) -> bool {
    if rest.len() < VERSION_LENGTH
        || !rest[0].is_ascii_digit()
        || !rest[1].is_ascii_digit()
        || rest[2] != b'.'
        || !rest[3].is_ascii_digit()
        || !rest[4].is_ascii_digit()
    {
        return false;
    }
    rest.len() == VERSION_LENGTH || equal_ignoring_case(rest.split_at(VERSION_LENGTH).1, ARM_SUFFIX)
}

const fn equal_ignoring_case(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut index = 0;
    while index < left.len() {
        if !left[index].eq_ignore_ascii_case(&right[index]) {
            return false;
        }
        index += 1;
    }
    true
}

#[must_use]
pub fn refused_runner_label(label: &str) -> Option<String> {
    refused(label.as_bytes()).then(|| {
        let replacement = if label.to_ascii_lowercase().ends_with("-arm") {
            RUNNER_ARM64
        } else {
            RUNNER_X64
        };
        format!(
            "runner label {label:?} is refused: GitHub Actions workflows run on {RUNNER_X64:?} or {RUNNER_ARM64:?} (arm64), never on another Ubuntu image or on the moving alias; use {replacement:?}"
        )
    })
}
