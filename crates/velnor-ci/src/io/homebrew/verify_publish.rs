// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::fmt::Write;

use velnor_release::{FormulaName, HomebrewConfig};

use super::Environment;
use super::homebrew_verify::{CASK_DIRECTORY, FORMULA_DIRECTORY, failure, read_rb_text, tap_lines};
use super::snapshot::{Side, Snapshot};
use super::stage::{stage_tap, write_record};
use crate::cli::VerifyArgs;
use crate::error::CiError;
use crate::homebrew_verify::{
    EntryKind, HomebrewVerifyError, Verified, VerifiedCask, detect_cask_rows, detect_rows,
    linux_packages,
};
use crate::io::append_outputs;

fn staged_formula_peers(
    snapshot: &Snapshot,
    config: &HomebrewConfig,
    verified: &[Verified<'_>],
) -> Result<Vec<(String, String)>, CiError> {
    let base_tree = snapshot.tree(Side::Base)?;
    let verified_names: BTreeSet<&FormulaName> =
        verified.iter().map(|item| &item.formula.name).collect();
    let mut peers = Vec::new();
    let mut seen = BTreeSet::new();
    for item in verified {
        for peer in config.conflict_component(&item.formula.name) {
            if verified_names.contains(&peer.name) || !seen.insert(peer.name.clone()) {
                continue;
            }
            let path = format!("{FORMULA_DIRECTORY}/{}.rb", peer.name);
            let Some(kind) = base_tree.get(&path) else {
                continue;
            };
            if !matches!(kind, EntryKind::File | EntryKind::Executable) {
                return Err(failure(&HomebrewVerifyError::NotRegularFile { path }));
            }
            if let Some(text) = read_rb_text(snapshot, Side::Base, FORMULA_DIRECTORY, &peer.name)? {
                peers.push((peer.name.to_string(), text));
            }
        }
    }
    Ok(peers)
}

fn staged_cask_peers(
    snapshot: &Snapshot,
    config: &HomebrewConfig,
    verified: &[VerifiedCask<'_>],
) -> Result<Vec<(String, String)>, CiError> {
    let base_tree = snapshot.tree(Side::Base)?;
    let verified_names: BTreeSet<&FormulaName> =
        verified.iter().map(|item| &item.cask.name).collect();
    let mut peers = Vec::new();
    let mut seen = BTreeSet::new();
    for item in verified {
        for peer in config.cask_conflict_component(&item.cask.name) {
            if verified_names.contains(&peer.name) || !seen.insert(peer.name.clone()) {
                continue;
            }
            let path = format!("{CASK_DIRECTORY}/{}.rb", peer.name);
            let Some(kind) = base_tree.get(&path) else {
                continue;
            };
            if !matches!(kind, EntryKind::File | EntryKind::Executable) {
                return Err(failure(&HomebrewVerifyError::NotRegularFile { path }));
            }
            if let Some(text) = read_rb_text(snapshot, Side::Base, CASK_DIRECTORY, &peer.name)? {
                peers.push((peer.name.to_string(), text));
            }
        }
    }
    Ok(peers)
}

pub(super) fn publish(
    args: &VerifyArgs,
    environment: &Environment,
    snapshot: &Snapshot,
    config: &HomebrewConfig,
    verified_formulas: &[Verified<'_>],
    verified_casks: &[VerifiedCask<'_>],
) -> Result<String, CiError> {
    if let Some(taps) = &args.stage_taps_under {
        let formula_peers = staged_formula_peers(snapshot, config, verified_formulas)?;
        let cask_peers = staged_cask_peers(snapshot, config, verified_casks)?;
        let mut formula_files: Vec<(String, &str)> = verified_formulas
            .iter()
            .map(|item| (item.formula.name.to_string(), item.text.as_str()))
            .collect();
        for (name, text) in &formula_peers {
            formula_files.push((name.clone(), text.as_str()));
        }
        let mut cask_files: Vec<(String, &str)> = verified_casks
            .iter()
            .map(|item| (item.cask.name.to_string(), item.text.as_str()))
            .collect();
        for (name, text) in &cask_peers {
            cask_files.push((name.clone(), text.as_str()));
        }
        stage_tap(
            taps,
            &environment.tap.brew_path().directory,
            &formula_files,
            &cask_files,
        )?;
    }
    let mut rows: Vec<_> = verified_formulas.iter().flat_map(detect_rows).collect();
    rows.extend(verified_casks.iter().flat_map(detect_cask_rows));
    let mut outputs = String::new();
    let mut report = String::new();
    for item in verified_formulas {
        let _ = writeln!(outputs, "formula-{}=changed", item.formula.name);
        let _ = writeln!(report, "{}: verified {}", item.formula.name, item.version);
    }
    for item in verified_casks {
        let _ = writeln!(outputs, "cask-{}=changed", item.cask.name);
        let _ = writeln!(report, "{}: verified {}", item.cask.name, item.version);
    }
    outputs.push_str(&tap_lines(environment));
    let packages = linux_packages(verified_formulas);
    if !packages.is_empty() {
        let _ = writeln!(outputs, "linux_packages={}", packages.join(","));
    }
    if let (Some(path), false) = (&args.detect_record, rows.is_empty()) {
        let text = serde_json::to_string(&rows)
            .map_err(|error| CiError::new(format!("cannot encode the record: {error}")))?;
        write_record(path, &text)?;
        let _ = writeln!(outputs, "detect_record={}", path.display());
    }
    append_outputs(&outputs)?;
    Ok(report)
}
