// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

#![allow(
    missing_docs,
    reason = "documentation comments are intentionally absent from this codebase"
)]
#![allow(
    clippy::missing_errors_doc,
    reason = "documentation comments are intentionally absent from this codebase"
)]
mod args;
mod build_identity;
mod compare;
mod daemon_run;
mod dispatch;
mod readiness_probe;
mod service;
mod state_directory;

pub use args::Cli;
pub use dispatch::run;
