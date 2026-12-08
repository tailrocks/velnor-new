// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::PathBuf;
use std::process::ExitStatus;

use velnor_rust::sha256_hex;

use super::super::super::units::Roots;
use super::super::inventory::{self, Evidence};
use super::outputs::{identity, output};
use super::{Builder, Identities, clock, generated};
use crate::error::CiError;

pub(super) fn record(
    builder: &Builder,
    entries: &Evidence,
    complete: bool,
    before: &Identities,
    started: &[clock::Clock],
    status: ExitStatus,
    compiler: bool,
) -> Result<(), CiError> {
    let mut evidence = entries.clone();
    if compiler && status.success() {
        evidence.targets.extend(generated::targets(
            &builder.workspaces,
            &builder.facts.config.nested_target_dirs,
            builder.target_triples(),
            entries,
            before,
        )?);
    }
    let roots = Roots::new(
        &builder.workspaces,
        &builder.facts.config.nested_target_dirs,
        builder.target_triples(),
    );
    let scan = |directory: &PathBuf| roots.scan(directory, status.success());
    let scanned = builder
        .directories
        .iter()
        .map(scan)
        .collect::<Result<Vec<_>, _>>()?;
    evidence.foreign_nested_targets = inventory::foreign_nested_targets(&scanned);
    let bytes = serde_json::to_vec(&evidence).map_err(|e| CiError::new(e.to_string()))?;
    let digest = sha256_hex(&bytes);
    for ((directory, started), units) in builder
        .directories
        .iter()
        .zip(started)
        .zip(scanned)
    {
        let store = directory.join(inventory::STORE);
        let saved = store.join(format!("{digest}.json"));
        if complete && status.success() {
            fs::create_dir_all(&store)
                .and_then(|()| fs::write(&saved, &bytes))
                .map_err(|e| CiError::new(format!("cannot save input inventory: {e}")))?;
        }
        for (unit, file) in units {
            if !output(&unit) {
                continue;
            }
            let current = identity(&file)?;
            let previous = before.get(&file);
            if previous == Some(&current) {
                continue;
            }
            let receipt = inventory::receipt_path(&file);
            let newer = current.1 > started.modified
                || previous.is_some() && current.1 == started.modified;
            if complete && status.success() && newer {
                let record = inventory::receipt(&file, saved.clone(), digest.clone())
                    .map_err(|e| CiError::new(e.to_string()))?;
                let text = serde_json::to_vec(&record).map_err(|e| CiError::new(e.to_string()))?;
                fs::write(&receipt, text)
                    .map_err(|e| CiError::new(format!("cannot save {}: {e}", receipt.display())))?;
            } else if receipt.exists() {
                fs::remove_file(&receipt).map_err(|e| {
                    CiError::new(format!("cannot invalidate {}: {e}", receipt.display()))
                })?;
            }
        }
    }
    Ok(())
}
