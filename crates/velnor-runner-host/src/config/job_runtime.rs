// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

pub(crate) const DEFAULT_MAX_JOB_RUNTIME_SECS: u64 = 6 * 60 * 60;
const MAX_JOB_RUNTIME_SECS: u64 = 7 * 24 * 60 * 60;

pub(super) const fn default_secs() -> u64 {
    DEFAULT_MAX_JOB_RUNTIME_SECS
}

pub(super) const fn is_default(secs: &u64) -> bool {
    *secs == DEFAULT_MAX_JOB_RUNTIME_SECS
}

pub(super) fn is_valid(secs: u64) -> bool {
    (1..=MAX_JOB_RUNTIME_SECS).contains(&secs)
}
