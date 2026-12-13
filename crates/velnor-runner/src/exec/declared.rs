// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputValue {
    Literal(String),
    Deferred,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeclaredInputs {
    Known(BTreeMap<String, InputValue>),
    Unknown(UnknownInputs),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnknownInputs {
    Whole,
    Name,
}
