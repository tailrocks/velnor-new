// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{PackageName, TargetName};

use crate::error::Reason;

pub(crate) fn harnesses(entries: Vec<String>) -> Result<Vec<(PackageName, TargetName)>, Reason> {
    entries
        .into_iter()
        .map(|entry| {
            let invalid = || Reason::InvalidValue {
                key: "nextest_harnesses",
                value: entry.clone(),
            };
            let (package, target) = entry.split_once(':').ok_or_else(invalid)?;
            Ok((
                PackageName::new(package).map_err(|_| invalid())?,
                TargetName::new(target).map_err(|_| invalid())?,
            ))
        })
        .collect()
}
