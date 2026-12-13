// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::path::Path;

use velnor_model::HOMEBREW_CONFIG_PATH;
use velnor_release::homebrew::MAX_FORMULA_BYTES;
use velnor_release::{FormulaConfig, FormulaName, HomebrewConfig, parse_config};

use super::snapshot::{Side, Snapshot};
use super::source::GitHubTapSource;
use super::stage::{stage_tap, write_record};
use super::verifier::GhVerifier;
use super::{CONFIG_LIMIT, Environment, environment};
use crate::cli::VerifyArgs;
use crate::error::CiError;
use crate::homebrew_verify::{
    Change, ChangeKind, Classification, EntryKind, HomebrewVerifyError, Tree, Verified, admit,
    check_case_collisions, check_layout, check_proposal, classify, detect_rows, linux_packages,
    rename_file_paths, rename_keys, same_repository_head, verify_formula,
};
use crate::io::http::{DEFAULT_TIMEOUT, HttpGitHub};
use crate::io::{append_outputs, current_dir, open_regular, read_limited};

const EVENT_VARIABLE: &str = "GITHUB_EVENT_PATH";
const EVENT_LIMIT: u64 = 16 << 20;
const FORMULA_DIRECTORY: &str = "Formula";
const NO_CHANGE: &str = "no formula changed\n";

fn failure(error: &HomebrewVerifyError) -> CiError {
    CiError::new(error.to_string())
}

fn parse_gated(text: &str) -> Result<BTreeSet<FormulaName>, CiError> {
    text.split(',')
        .filter(|part| !part.is_empty())
        .map(|part| FormulaName::parse(part).map_err(|error| CiError::new(error.to_string())))
        .collect()
}

fn read_event(repository: &str) -> Result<crate::homebrew_verify::PullRequestEvent, CiError> {
    let Some(path) = std::env::var_os(EVENT_VARIABLE).filter(|path| !path.is_empty()) else {
        return Err(CiError::new(format!(
            "set {EVENT_VARIABLE} to the pull request event"
        )));
    };
    let path = Path::new(&path);
    let file = open_regular(path)
        .ok_or_else(|| CiError::new(format!("{} is not a regular file", path.display())))?;
    let bytes = read_limited(file, EVENT_LIMIT)
        .map_err(|error| CiError::new(format!("cannot read {}: {error}", path.display())))?;
    let text = String::from_utf8(bytes)
        .map_err(|_| CiError::new(format!("{} is not UTF-8", path.display())))?;
    same_repository_head(&text, repository)
        .map_err(|error| failure(&error))?
        .ok_or_else(|| CiError::new("GITHUB_EVENT_PATH is not a pull request event"))
}

fn guard(
    changes: &[Change],
    tree: &Tree,
    event: &crate::homebrew_verify::PullRequestEvent,
) -> Result<Classification, CiError> {
    let classification = classify(changes).map_err(|error| failure(&error))?;
    if let Some(head_ref) = &event.head_ref {
        check_proposal(head_ref, changes, tree).map_err(|error| failure(&error))?;
    }
    classification
        .check_regular(tree)
        .map_err(|error| failure(&error))?;
    check_case_collisions(tree.entries().map(|(path, _)| path)).map_err(|error| failure(&error))?;
    Ok(classification)
}

fn config_at(snapshot: &Snapshot, side: Side) -> Result<HomebrewConfig, CiError> {
    let config = HOMEBREW_CONFIG_PATH;
    let path = config.as_str();
    let bytes = snapshot
        .show(side, path, CONFIG_LIMIT)?
        .ok_or_else(|| CiError::new(format!("{path} does not exist {}", side.describe())))?;
    let text = String::from_utf8(bytes)
        .map_err(|_| CiError::new(format!("{path} is not UTF-8 {}", side.describe())))?;
    parse_config(&text).map_err(|error| CiError::new(error.to_string()))
}

fn check_resolvers(
    snapshot: &Snapshot,
    tree: &Tree,
    config: &HomebrewConfig,
) -> Result<(), CiError> {
    let mut keys = BTreeMap::new();
    for path in rename_file_paths(tree) {
        if matches!(
            tree.get(path),
            Some(EntryKind::File | EntryKind::Executable)
        ) {
            let bytes = snapshot
                .show(Side::Head, path, CONFIG_LIMIT)?
                .unwrap_or_default();
            keys.insert(
                path.to_owned(),
                rename_keys(path, &bytes).map_err(|error| failure(&error))?,
            );
        }
    }
    let names: Vec<&FormulaName> = config
        .formulas
        .iter()
        .map(|formula| &formula.name)
        .collect();
    check_layout(tree, &names, &keys).map_err(|error| failure(&error))
}

fn formula_text(
    snapshot: &Snapshot,
    side: Side,
    name: &FormulaName,
) -> Result<Option<String>, CiError> {
    let path = format!("{FORMULA_DIRECTORY}/{name}.rb");
    snapshot
        .show(side, &path, MAX_FORMULA_BYTES as u64)?
        .map(|bytes| {
            String::from_utf8(bytes)
                .map_err(|_| failure(&HomebrewVerifyError::NotUtf8 { path: path.clone() }))
        })
        .transpose()
}

fn verify_all<'a>(
    snapshot: &Snapshot,
    classification: &Classification,
    changed: &[&'a FormulaConfig],
    environment: &Environment,
) -> Result<Vec<Verified<'a>>, CiError> {
    let base_tree = snapshot.tree(Side::Base)?;
    for (name, kind) in &classification.formulas {
        let path = format!("{FORMULA_DIRECTORY}/{name}.rb");
        if *kind != ChangeKind::Added
            && *kind != ChangeKind::Deleted
            && !matches!(
                base_tree.get(&path),
                Some(EntryKind::File | EntryKind::Executable)
            )
        {
            return Err(failure(&HomebrewVerifyError::NotRegularFile { path }));
        }
    }
    let source = GitHubTapSource::new(HttpGitHub::new(
        environment.api.clone(),
        environment.token.clone(),
        DEFAULT_TIMEOUT,
    ));
    let attester = GhVerifier::new(environment.gh_version.clone(), environment.token.clone());
    let mut verified = Vec::new();
    let mut failures = Vec::new();
    for formula in changed {
        let head = formula_text(snapshot, Side::Head, &formula.name)?.unwrap_or_default();
        let added = classification.formulas.get(&formula.name) == Some(&ChangeKind::Added);
        let base = if added {
            None
        } else {
            formula_text(snapshot, Side::Base, &formula.name)?
        };
        match verify_formula(
            formula,
            &environment.tap,
            base.as_deref(),
            &head,
            &source,
            &attester,
        ) {
            Ok(item) => verified.push(item),
            Err(error) => failures.push(error.to_string()),
        }
    }
    if failures.is_empty() {
        Ok(verified)
    } else {
        Err(CiError::new(failures.join("\n")))
    }
}

fn tap_lines(environment: &Environment) -> String {
    let path = environment.tap.brew_path();
    format!("tap={}\ntap_dir={}\n", path.tap, path.directory)
}

fn staged_conflict_peers(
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
            if let Some(text) = formula_text(snapshot, Side::Base, &peer.name)? {
                peers.push((peer.name.to_string(), text));
            }
        }
    }
    Ok(peers)
}

fn publish(
    args: &VerifyArgs,
    environment: &Environment,
    snapshot: &Snapshot,
    config: &HomebrewConfig,
    verified: &[Verified<'_>],
) -> Result<String, CiError> {
    if let Some(taps) = &args.stage_taps_under {
        let peers = staged_conflict_peers(snapshot, config, verified)?;
        let mut files: Vec<(String, &str)> = verified
            .iter()
            .map(|item| (item.formula.name.to_string(), item.text.as_str()))
            .collect();
        for (name, text) in &peers {
            files.push((name.clone(), text.as_str()));
        }
        stage_tap(taps, &environment.tap.brew_path().directory, &files)?;
    }
    let rows: Vec<_> = verified.iter().flat_map(detect_rows).collect();
    let mut outputs = String::new();
    let mut report = String::new();
    for item in verified {
        let _ = writeln!(outputs, "formula-{}=changed", item.formula.name);
        let _ = writeln!(report, "{}: verified {}", item.formula.name, item.version);
    }
    outputs.push_str(&tap_lines(environment));
    let packages = linux_packages(verified);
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

pub(super) fn verify(args: &VerifyArgs) -> Result<String, CiError> {
    let gated = parse_gated(&args.gated)?;
    let environment = environment()?;
    let event = read_event(&environment.tap.to_string())?;
    let snapshot = Snapshot::open(
        &current_dir()?,
        (event.base_sha.as_str(), event.head_sha.as_str()),
    )?;
    let changes = snapshot.changes()?;
    let tree = snapshot.tree(Side::Head)?;
    let classification = guard(&changes, &tree, &event)?;
    let side = if classification.formulas.is_empty() {
        Side::Head
    } else {
        Side::Base
    };
    let config = config_at(&snapshot, side)?;
    let admitted = admit(&classification, &config, &gated).map_err(|error| failure(&error))?;
    check_resolvers(&snapshot, &tree, &config)?;
    if admitted.is_empty() {
        append_outputs(&tap_lines(&environment))?;
        return Ok(NO_CHANGE.to_owned());
    }
    let verified = verify_all(&snapshot, &classification, &admitted, &environment)?;
    publish(args, &environment, &snapshot, &config, &verified)
}
