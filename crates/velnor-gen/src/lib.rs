// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

mod advice;
pub mod cli;
mod delta_cache;
mod drifts;
mod entry;
mod error;
mod external;
mod helper_gate;
mod homebrew;
mod image;
mod image_error;
pub mod io;
mod job_authority;
mod key_gates;
mod mise_version;
mod plan_render;
mod release;
mod reusable;
mod self_hosted;
mod tag;
mod workflow_triggers;

pub use crate::release::{release_ruleset, release_ruleset_drift};
pub use advice::{NO_FULL_RUN_NOTE, SPARSE_SUGGESTION_BYTES, notes, sparse_note, suggest_groups};
pub use drifts::{Drift, drift};
pub use entry::{
    Generated, build_commit, expected_files, expected_over, expected_traced, expected_with_notes,
    generated_files, generated_with_notes, plan_generate,
};
pub use error::{ExternalWorkflowError, GenerateError, PrivateSourcesRefusal};
pub use external::external_skips;
pub use helper_gate::require_compatible;
pub use homebrew::TAP_HELPER;
pub use image_error::ImageError;
pub use job_authority::{
    Identity as JobAuthorityIdentity, JobAuthorityError, identity_of as job_authority_identity,
    workflows as job_authority_workflows,
};
pub use key_gates::{ConfigFile, KeyGate, check_config_keys, key_gates, required_helper};
pub use release::{MACHO_HELPER, PREVIEW_HELPER};
pub use tag::check_tag;
pub use velnor_rust::UBUNTU_2604_HELPER;
pub use velnor_workflows::HELPER_COMMANDS;

pub const COMPATIBLE_HELPER_SERIES: (u64, u64) = (0, 1);
pub const HELPER_MINIMUM: (u64, u64, u64) = (0, 1, 81);
pub const TAG_PUSH_HELPER: (u64, u64, u64) = (0, 1, 98);
pub const BUDGET_HELPER: (u64, u64, u64) = (0, 1, 92);
/// The first release whose `velnor-ci` accepts the `test_lane` key (and runs `lane-guard`).
pub const TEST_LANE_HELPER: (u64, u64, u64) = (0, 1, 93);
/// The first release whose `velnor-ci` accepts `job` in a `[[test_lane]]` table.
// helper-gate: first in tools-v0.1.107 via 9d5c60385d
pub const TEST_LANE_JOB_HELPER: (u64, u64, u64) = (0, 1, 107);
pub const SPARSE_HINT_HELPER: (u64, u64, u64) = (0, 1, 103);
pub const NEXTEST_WEAKENINGS_HELPER: (u64, u64, u64) = (0, 1, 126);
// helper-gate: first in tools-v0.1.130 via 4eb4bcef48
pub const FILE_TASK_HELPER: (u64, u64, u64) = (0, 1, 130);
// helper-gate: first in tools-v0.1.125 via b4b3f10d8d
pub const CLEANUP_RUNNER_HELPER: (u64, u64, u64) = (0, 1, 125);
// helper-gate: first in tools-v0.1.130 via 17be80420c
pub const GATE_RUNNER_HELPER: (u64, u64, u64) = (0, 1, 130);
pub use velnor_render::IMAGE_OCI_HELPER;

mod zigbuild;
