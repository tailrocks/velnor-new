// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupUpload {
    pub position: usize,
    pub name: String,
    pub paths: Vec<String>,
    pub retention_days: u8,
}
