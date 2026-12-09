// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

mod advice;
pub mod cli;
mod delta_cache;
mod drifts;
mod entry;
mod error;
mod external;
mod gate_dump;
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
mod tag;
mod workflow_triggers;

pub use crate::release::{release_ruleset, release_ruleset_drift};
pub use advice::{NO_FULL_RUN_NOTE, SPARSE_SUGGESTION_BYTES, notes, sparse_note, suggest_groups};
pub use drifts::{Drift, drift};
pub use entry::{
    build_commit, expected_files, expected_over, expected_with_notes, generated_files,
    generated_with_notes, plan_generate,
};
pub use error::{ExternalWorkflowError, GenerateError, PrivateSourcesRefusal};
pub use external::external_skips;
pub use gate_dump::helper_gates_tsv;
pub use helper_gate::require_compatible;
pub use image_error::ImageError;
pub use job_authority::{
    Identity as JobAuthorityIdentity, JobAuthorityError, identity_of as job_authority_identity,
    workflows as job_authority_workflows,
};
pub use key_gates::{ConfigFile, KeyGate, check_config_keys, key_gates, required_helper};
pub use tag::check_tag;
pub use velnor_workflows::HELPER_COMMANDS;

pub const COMPATIBLE_HELPER_SERIES: (u64, u64) = (0, 1);

mod zigbuild;
