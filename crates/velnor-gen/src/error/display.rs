// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt;

use super::GenerateError;

pub(super) fn fmt_helper_gate(error: &GenerateError, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    match error {
        GenerateError::ApartLaneHelperTooOld(version) => write!(
            f,
            "velnor-ci {version} refuses an exclusive test_lane with its own runner that builds only with features workspace_features already turns on; pin velnor-ci 0.1.120 or later with `velnor-gen pin-helper 0.1.120`, or add a feature of its own to the lane"
        ),
        GenerateError::ApartWasteHelperTooOld(version) => write!(
            f,
            "velnor-ci {version} counts a unit built on the runner of an exclusive test_lane and again in the root job as a repeated compilation; pin velnor-ci 0.1.123 or later with `velnor-gen pin-helper 0.1.123`"
        ),
        GenerateError::MergeGroupHelperTooOld(version) => write!(
            f,
            "velnor-ci {version} cannot tell whether a merge_group run passed, which skip_push_after_merge_group needs; pin velnor-ci 0.1.103 or later with `velnor-gen pin-helper 0.1.103`"
        ),
        GenerateError::DocsHelperTooOld(version) => write!(
            f,
            "velnor-ci {version} does not know the docs key of .velnor/rust-ci.toml; pin velnor-ci 0.1.97 or later with `velnor-gen pin-helper 0.1.97`"
        ),
        GenerateError::CheckAloneHelperTooOld(version) => write!(
            f,
            "velnor-ci {version} does not know the check_alone key of .velnor/rust-ci.toml; pin velnor-ci 0.1.97 or later with `velnor-gen pin-helper 0.1.97`"
        ),
        _ => unreachable!(),
    }
}
