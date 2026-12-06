// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};

use crate::tools_home::roots;
use crate::tree_removal::remove_tree;

const NOT_REMOVED: &str = "a tool directory could not be removed";

pub(super) fn clear_home(home: &Path) -> Result<(), &'static str> {
    let owned: Vec<PathBuf> = roots(home)
        .and_then(|found| found.all())
        .map_err(|refusal| refusal.reason())?
        .into_iter()
        .filter_map(|(_, root)| root)
        .collect();
    owned
        .iter()
        .try_for_each(|target| remove_tree(target))
        .map_err(|_| NOT_REMOVED)
}
