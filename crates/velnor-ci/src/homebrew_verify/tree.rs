// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use super::error::HomebrewVerifyError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    File,
    Executable,
    Symlink,
    Gitlink,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tree {
    entries: BTreeMap<String, EntryKind>,
}

impl Tree {
    pub fn parse(bytes: &[u8]) -> Result<Self, HomebrewVerifyError> {
        let malformed =
            || HomebrewVerifyError::Malformed("git printed a malformed tree".to_owned());
        let mut entries = BTreeMap::new();
        for record in bytes.split(|byte| *byte == 0).filter(|r| !r.is_empty()) {
            let tab = record
                .iter()
                .position(|byte| *byte == b'\t')
                .ok_or_else(malformed)?;
            let meta = std::str::from_utf8(&record[..tab]).map_err(|_| malformed())?;
            let mode = meta.split(' ').next().ok_or_else(malformed)?;
            let kind = match mode {
                "100644" => EntryKind::File,
                "100755" => EntryKind::Executable,
                "120000" => EntryKind::Symlink,
                "160000" => EntryKind::Gitlink,
                _ => return Err(malformed()),
            };
            let path = String::from_utf8_lossy(&record[tab + 1..]).into_owned();
            entries.insert(path, kind);
        }
        Ok(Self { entries })
    }

    #[must_use]
    pub fn get(&self, path: &str) -> Option<EntryKind> {
        self.entries.get(path).copied()
    }

    pub fn entries(&self) -> impl Iterator<Item = (&str, EntryKind)> {
        self.entries
            .iter()
            .map(|(path, kind)| (path.as_str(), *kind))
    }
}
