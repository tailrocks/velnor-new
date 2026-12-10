// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::error::HomebrewVerifyError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeKind {
    Added,
    Modified,
    Deleted,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub kind: ChangeKind,
    pub path: String,
}

fn malformed(what: &str) -> HomebrewVerifyError {
    HomebrewVerifyError::Malformed(format!("git printed a malformed {what}"))
}

pub fn parse_changes(bytes: &[u8]) -> Result<Vec<Change>, HomebrewVerifyError> {
    let mut fields: Vec<&[u8]> = bytes.split(|byte| *byte == 0).collect();
    if fields.last().is_some_and(|last| last.is_empty()) {
        fields.pop();
    }
    if !fields.len().is_multiple_of(2) {
        return Err(malformed("change list"));
    }
    fields
        .chunks(2)
        .map(|pair| {
            let kind = match pair[0] {
                b"A" => ChangeKind::Added,
                b"M" | b"T" => ChangeKind::Modified,
                b"D" => ChangeKind::Deleted,
                _ => return Err(malformed("change status")),
            };
            Ok(Change {
                kind,
                path: String::from_utf8_lossy(pair[1]).into_owned(),
            })
        })
        .collect()
}
