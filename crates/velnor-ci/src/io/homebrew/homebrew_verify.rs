// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use velnor_model::HOMEBREW_CONFIG_PATH;
use velnor_release::homebrew::MAX_FORMULA_BYTES;
use velnor_release::{FormulaName, HomebrewConfig, parse_config};

use super::snapshot::{Side, Snapshot};
use super::source::GitHubTapSource;
use super::verifier::GhVerifier;
use super::verify_publish::publish;
use super::{CONFIG_LIMIT, Environment, environment};
use crate::cli::VerifyArgs;
use crate::error::CiError;
use crate::homebrew_verify::{
    Admitted, Change, ChangeKind, Classification, EntryKind, HomebrewVerifyError, Tree, Verified,
    VerifiedCask, admit, check_case_collisions, check_cask_layout, check_layout, check_proposal,
    classify, rename_file_paths, rename_keys, same_repository_head, verify_cask, verify_formula,
};
use crate::io::http::{DEFAULT_TIMEOUT, HttpGitHub};
use crate::io::{append_outputs, current_dir, open_regular, read_limited};

const EVENT_VARIABLE: &str = "GITHUB_EVENT_PATH";
const EVENT_LIMIT: u64 = 16 << 20;
pub(super) const FORMULA_DIRECTORY: &str = "Formula";
pub(super) const CASK_DIRECTORY: &str = "Casks";
const NO_CHANGE: &str = "no formula changed\n";

pub(super) fn failure(error: &HomebrewVerifyError) -> CiError {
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
    let formula_names: Vec<&FormulaName> = config
        .formulas
        .iter()
        .map(|formula| &formula.name)
        .collect();
    check_layout(tree, &formula_names, &keys).map_err(|error| failure(&error))?;
    let cask_names: Vec<&FormulaName> = config.casks.iter().map(|cask| &cask.name).collect();
    check_cask_layout(tree, &cask_names, &keys).map_err(|error| failure(&error))
}

pub(super) fn read_rb_text(
    snapshot: &Snapshot,
    side: Side,
    directory: &str,
    name: &FormulaName,
) -> Result<Option<String>, CiError> {
    let path = format!("{directory}/{name}.rb");
    snapshot
        .show(side, &path, MAX_FORMULA_BYTES as u64)?
        .map(|bytes| {
            String::from_utf8(bytes)
                .map_err(|_| failure(&HomebrewVerifyError::NotUtf8 { path: path.clone() }))
        })
        .transpose()
}

fn check_base_entries(
    base_tree: &Tree,
    directory: &str,
    changes: &BTreeMap<FormulaName, ChangeKind>,
) -> Result<(), CiError> {
    for (name, kind) in changes {
        let path = format!("{directory}/{name}.rb");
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
    Ok(())
}

fn verify_all<'a>(
    snapshot: &Snapshot,
    classification: &Classification,
    admitted: &Admitted<'a>,
    environment: &Environment,
) -> Result<(Vec<Verified<'a>>, Vec<VerifiedCask<'a>>), CiError> {
    let base_tree = snapshot.tree(Side::Base)?;
    check_base_entries(&base_tree, FORMULA_DIRECTORY, &classification.formulas)?;
    check_base_entries(&base_tree, CASK_DIRECTORY, &classification.casks)?;
    let source = GitHubTapSource::new(HttpGitHub::new(
        environment.api.clone(),
        environment.token.clone(),
        DEFAULT_TIMEOUT,
    ));
    let attester = GhVerifier::new(environment.gh_version.clone(), environment.token.clone());
    let mut verified_formulas = Vec::new();
    let mut verified_casks = Vec::new();
    let mut failures = Vec::new();
    for formula in &admitted.formulas {
        let head = read_rb_text(snapshot, Side::Head, FORMULA_DIRECTORY, &formula.name)?
            .unwrap_or_default();
        let added = classification.formulas.get(&formula.name) == Some(&ChangeKind::Added);
        let base = if added {
            None
        } else {
            read_rb_text(snapshot, Side::Base, FORMULA_DIRECTORY, &formula.name)?
        };
        match verify_formula(
            formula,
            &environment.tap,
            base.as_deref(),
            &head,
            &source,
            &attester,
        ) {
            Ok(item) => verified_formulas.push(item),
            Err(error) => failures.push(error.to_string()),
        }
    }
    for cask in &admitted.casks {
        let head =
            read_rb_text(snapshot, Side::Head, CASK_DIRECTORY, &cask.name)?.unwrap_or_default();
        let added = classification.casks.get(&cask.name) == Some(&ChangeKind::Added);
        let base = if added {
            None
        } else {
            read_rb_text(snapshot, Side::Base, CASK_DIRECTORY, &cask.name)?
        };
        match verify_cask(
            cask,
            &environment.tap,
            base.as_deref(),
            &head,
            &source,
            &attester,
        ) {
            Ok(item) => verified_casks.push(item),
            Err(error) => failures.push(error.to_string()),
        }
    }
    if failures.is_empty() {
        Ok((verified_formulas, verified_casks))
    } else {
        Err(CiError::new(failures.join("\n")))
    }
}

pub(super) fn tap_lines(environment: &Environment) -> String {
    let path = environment.tap.brew_path();
    format!("tap={}\ntap_dir={}\n", path.tap, path.directory)
}

pub(super) fn verify(args: &VerifyArgs) -> Result<String, CiError> {
    let gated_formulas = parse_gated(&args.gated)?;
    let gated_casks = parse_gated(&args.gated_casks)?;
    let environment = environment()?;
    let event = read_event(&environment.tap.to_string())?;
    let snapshot = Snapshot::open(
        &current_dir()?,
        (event.base_sha.as_str(), event.head_sha.as_str()),
    )?;
    let changes = snapshot.changes()?;
    let tree = snapshot.tree(Side::Head)?;
    let classification = guard(&changes, &tree, &event)?;
    let side = if classification.formulas.is_empty() && classification.casks.is_empty() {
        Side::Head
    } else {
        Side::Base
    };
    let config = config_at(&snapshot, side)?;
    let admitted = admit(&classification, &config, &gated_formulas, &gated_casks)
        .map_err(|error| failure(&error))?;
    check_resolvers(&snapshot, &tree, &config)?;
    if admitted.formulas.is_empty() && admitted.casks.is_empty() {
        append_outputs(&tap_lines(&environment))?;
        return Ok(NO_CHANGE.to_owned());
    }
    let (verified_formulas, verified_casks) =
        verify_all(&snapshot, &classification, &admitted, &environment)?;
    publish(
        args,
        &environment,
        &snapshot,
        &config,
        &verified_formulas,
        &verified_casks,
    )
}
