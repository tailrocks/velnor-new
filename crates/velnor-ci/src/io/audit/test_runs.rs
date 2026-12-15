// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use velnor_rust::resolve;

use super::inventory::unresolved;
use crate::error::CiError;

const TEST_TARGETS: &str = "velnor-test-targets.jsonl";

pub(super) fn runner_temp() -> Option<PathBuf> {
    std::env::var_os("RUNNER_TEMP")
        .filter(|temp| !temp.is_empty())
        .map(PathBuf::from)
}

fn records() -> Option<PathBuf> {
    runner_temp().map(|temp| temp.join(TEST_TARGETS))
}

pub(super) fn record(target: Option<&Path>) -> Result<(), CiError> {
    let (Some(target), Some(records)) = (target, records()) else {
        return Ok(());
    };
    let failed = |error: &dyn std::fmt::Display| {
        CiError::new(format!("cannot write {}: {error}", records.display()))
    };
    let mut line = serde_json::to_string(target).map_err(|error| failed(&error))?;
    line.push('\n');
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(&records)
        .and_then(|mut file| file.write_all(line.as_bytes()))
        .map_err(|error| failed(&error))
}

pub(super) fn executed_runs() -> Result<Option<BTreeSet<String>>, CiError> {
    if runner_temp().is_none() {
        return Ok(None);
    }
    Ok(super::super::activity::invocations()?
        .as_deref()
        .and_then(crate::cache_prune::executed_runs))
}

pub(super) fn target_directories() -> Result<Vec<PathBuf>, CiError> {
    let Some(records) = records() else {
        return Ok(Vec::new());
    };
    let failed = |error: &dyn std::fmt::Display| {
        CiError::new(format!("cannot read {}: {error}", records.display()))
    };
    let text = match fs::read_to_string(&records) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(failed(&error)),
    };
    text.lines()
        .map(|line| {
            let target: PathBuf = serde_json::from_str(line).map_err(|error| failed(&error))?;
            resolve(&target).map_err(|error| unresolved(&target, &error))
        })
        .collect()
}
