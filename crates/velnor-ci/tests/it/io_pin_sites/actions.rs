// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::forms::{Site, Tool, channel, site, token};

const MBX_ACTION: &str = "jdx/mr-boxington-action@";

fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

#[derive(Clone, Copy)]
pub(super) struct ActionStep {
    key_column: usize,
    in_with: bool,
    mbx: bool,
}

pub(super) fn action_input(
    step: &mut Option<ActionStep>,
    line_no: usize,
    line: &str,
    out: &mut Vec<Site>,
) {
    let trimmed = line.trim_start();
    if trimmed.is_empty() {
        return;
    }
    let column = indent(line);
    if step.is_some_and(|open| column < open.key_column) {
        *step = None;
    }
    let (key_column, entry) = match trimmed.strip_prefix("- ") {
        Some(rest) => (column + 2, rest.trim_start()),
        None => (column, trimmed),
    };
    if let Some(action) = entry.strip_prefix("uses:") {
        *step = Some(ActionStep {
            key_column,
            in_with: false,
            mbx: action.trim_start().starts_with(MBX_ACTION),
        });
        return;
    }
    let Some(open) = step.as_mut() else {
        return;
    };
    if column == open.key_column {
        open.in_with = entry.starts_with("with:");
        return;
    }
    if !open.in_with {
        return;
    }
    if let Some(value) = trimmed.strip_prefix("toolchain:") {
        let form = if open.mbx {
            "mbx action toolchain"
        } else {
            "action toolchain input"
        };
        let value = channel(value.trim_start()).unwrap_or_default();
        out.push(site(Tool::Rust, form, line_no, &value).at(column));
    }
    if open.mbx
        && let Some(value) = trimmed.strip_prefix("version:")
    {
        let value = token(value.trim_start_matches([' ', '\'', '"']));
        out.push(site(Tool::Mbx, "mbx action version", line_no, value).at(column));
    }
}
