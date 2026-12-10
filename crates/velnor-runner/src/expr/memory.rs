// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
// SPDX-FileContributor: tailrocks/velnor-legacy@1b9fc0388925d21ff44ba1be5027684c38c8e4c9 crates/velnor-runner/src/expression/eval.rs

use super::error::ExprError;
use super::node::Node;
use super::render::{Argument, template_expression};
use super::template::Part;
use super::value::Value;

const MAX_MEMORY_BYTES: usize = 10 * 1024 * 1024;
const STRING_BASE_OVERHEAD: usize = 26;
const BYTES_PER_UTF16_UNIT: usize = 2;
pub(crate) const MIN_OBJECT_BYTES: usize = 24;

#[derive(Clone, Copy)]
pub(crate) enum Subject<'a> {
    Node(&'a Node),
    Template(&'a [Part<'a>]),
}

impl Subject<'_> {
    fn expression(self) -> String {
        match self {
            Subject::Node(node) => node.to_expression(),
            Subject::Template(parts) => template_expression(parts, Argument::Parsed),
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Origin {
    Computed,
    Context,
    Projection(usize),
}

pub(crate) struct MemoryCounter<'a> {
    subject: Subject<'a>,
    bytes: usize,
    depths: Vec<usize>,
    active_depths: usize,
}

impl<'a> MemoryCounter<'a> {
    pub(crate) fn new(subject: Subject<'a>) -> Self {
        Self {
            subject,
            bytes: 0,
            depths: Vec::new(),
            active_depths: 0,
        }
    }

    pub(crate) fn add(&mut self, value: &str) -> Result<(), ExprError> {
        if value.is_empty() {
            return Ok(());
        }
        self.add_units(utf16_len(value))
    }

    pub(crate) fn add_units(&mut self, units: usize) -> Result<(), ExprError> {
        self.add_bytes(string_bytes(units))
    }

    pub(crate) fn add_bytes(&mut self, bytes: usize) -> Result<(), ExprError> {
        self.bytes = self.bytes.saturating_add(bytes);
        self.check()
    }

    pub(crate) fn add_amount(
        &mut self,
        depth: usize,
        bytes: usize,
        trim: bool,
    ) -> Result<(), ExprError> {
        if trim {
            while self.active_depths > depth + 1 {
                self.active_depths -= 1;
                let released = std::mem::take(&mut self.depths[self.active_depths]);
                self.bytes = self.bytes.saturating_sub(released);
            }
        }
        if self.depths.len() <= depth {
            self.depths.resize(depth + 1, 0);
        }
        self.active_depths = self.active_depths.max(depth + 1);
        self.depths[depth] = self.depths[depth].saturating_add(bytes);
        self.add_bytes(bytes)
    }

    pub(crate) fn charge(
        &mut self,
        depth: usize,
        value: &Value,
        origin: Origin,
    ) -> Result<(), ExprError> {
        match origin {
            Origin::Projection(bytes) => self.add_amount(depth, bytes, false),
            Origin::Context if value.is_primitive() && !matches!(value, Value::Null) => {
                self.add_amount(depth, MIN_OBJECT_BYTES, false)?;
                self.add_amount(depth, value_bytes(value), false)
            }
            Origin::Computed | Origin::Context => {
                self.add_amount(depth, value_bytes(value), value.is_primitive())
            }
        }
    }

    fn check(&self) -> Result<(), ExprError> {
        if self.bytes > MAX_MEMORY_BYTES {
            return Err(ExprError::evaluation(format!(
                "The maximum allowed memory size was exceeded while evaluating the following expression: {}",
                self.subject.expression()
            )));
        }
        Ok(())
    }
}

pub(crate) fn string_bytes(units: usize) -> usize {
    STRING_BASE_OVERHEAD.saturating_add(units.saturating_mul(BYTES_PER_UTF16_UNIT))
}

fn value_bytes(value: &Value) -> usize {
    match value {
        Value::String(text) => string_bytes(utf16_len(text)),
        _ => MIN_OBJECT_BYTES,
    }
}

pub(crate) fn utf16_len(text: &str) -> usize {
    let non_continuation = text.chars().count();
    if non_continuation == text.len() {
        return non_continuation;
    }
    non_continuation + text.bytes().filter(|byte| *byte >= 0xF0).count()
}
