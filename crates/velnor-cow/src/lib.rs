// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

#![forbid(unsafe_code)]

mod engine;
mod error;
mod receipt;
mod walk;

pub use engine::{CloneReport, CowEngine, CowPolicy};
pub use error::CowError;
pub use receipt::{EntryKind, ReceiptEntry, ReceiptV3};
