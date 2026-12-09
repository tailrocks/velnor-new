// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

pub const RUNNER_X64: &str = "ubuntu-26.04";
pub const RUNNER_ARM64: &str = "ubuntu-26.04-arm";

const PREFIX: &[u8] = b"ubuntu-";
const ALIAS: &[u8] = b"latest";
const STEM_LENGTH: usize = 5;

pub(crate) const fn refused(value: &[u8]) -> bool {
    if value.len() <= PREFIX.len() {
        return false;
    }
    let (head, rest) = value.split_at(PREFIX.len());
    if !equal_ignoring_case(head, PREFIX) {
        return false;
    }
    equal_ignoring_case(rest, ALIAS) || retired_stem(rest)
}

const fn retired_stem(rest: &[u8]) -> bool {
    if rest.len() < STEM_LENGTH
        || !rest[0].is_ascii_digit()
        || !rest[1].is_ascii_digit()
        || rest[2] != b'.'
        || !rest[3].is_ascii_digit()
        || !rest[4].is_ascii_digit()
        || (rest.len() > STEM_LENGTH && rest[STEM_LENGTH] != b'-')
    {
        return false;
    }
    !equal_ignoring_case(
        rest.split_at(STEM_LENGTH).0,
        RUNNER_X64.split_at(PREFIX.len()).1.as_bytes(),
    )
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
        let suffix = label
            .get(PREFIX.len() + STEM_LENGTH..)
            .filter(|_| !label[PREFIX.len()..].eq_ignore_ascii_case("latest"))
            .unwrap_or_default();
        let replacement = format!("{RUNNER_X64}{}", suffix.to_ascii_lowercase());
        format!(
            "runner label {label:?} is refused: it names an Ubuntu image other than {RUNNER_X64:?} or the moving alias, and GitHub Actions workflows run on {RUNNER_X64:?} or {RUNNER_ARM64:?} (arm64), each with the same suffix when a runner pool needs one; use {replacement:?}"
        )
    })
}
