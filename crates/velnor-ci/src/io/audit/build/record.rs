// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::*;
use std::process::ExitStatus;
use velnor_rust::sha256_hex;

impl Builder<'_> {
    pub(super) fn record(
        &self,
        entries: &Evidence,
        complete: bool,
        before: &Identities,
        started: &[clock::Clock],
        status: ExitStatus,
        compiler: bool,
    ) -> Result<(), CiError> {
        let mut evidence = entries.clone();
        if compiler && status.success() {
            evidence
                .targets
                .extend(generated::targets(&self.workspaces, entries, before)?);
        }
        let bytes = serde_json::to_vec(&evidence).map_err(|e| CiError::new(e.to_string()))?;
        let digest = sha256_hex(&bytes);
        let roots = Roots::new(&self.workspaces);
        let scanned = self
            .directories
            .iter()
            .map(|directory| roots.scan(directory, status.success()))
            .collect::<Result<Vec<_>, _>>()?;
        for ((directory, started), units) in self.directories.iter().zip(started).zip(scanned) {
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
                    let text =
                        serde_json::to_vec(&record).map_err(|e| CiError::new(e.to_string()))?;
                    fs::write(&receipt, text).map_err(|e| {
                        CiError::new(format!("cannot save {}: {e}", receipt.display()))
                    })?;
                } else if receipt.exists() {
                    fs::remove_file(&receipt).map_err(|e| {
                        CiError::new(format!("cannot invalidate {}: {e}", receipt.display()))
                    })?;
                }
            }
        }
        Ok(())
    }
}
