// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

#![cfg(target_os = "macos")]

mod clone;
mod flags;
mod immutable;
mod peer;
mod process;

pub use clone::clonefileat;
pub use flags::CloneFlags;
pub use immutable::{clear_immutable_fd, clear_immutable_path};
pub use peer::peer_pid;
pub use process::current_dir_of;

#[cfg(test)]
mod tests;
