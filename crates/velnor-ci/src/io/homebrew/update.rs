// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt::Write;
use std::path::Path;

use velnor_model::HOMEBREW_CONFIG_PATH;
use velnor_release::homebrew::{Existing, MAX_FORMULA_BYTES};
use velnor_release::{CaskConfig, FormulaConfig, FormulaName, HomebrewConfig, SourceRepo};

use super::candidate::{Candidate, resolve};
use super::source::GitHubTapSource;
use super::verifier::GhVerifier;
use super::{
    CASK_DIRECTORY, FORMULA_DIRECTORY, environment, managed_paths, nonempty, read_beneath,
    read_config,
};
use crate::cli::UpdateArgs;
use crate::error::CiError;
use crate::homebrew::{Limits, Outcome, UpdateError, UpdateMode, update_cask, update_formula};
use crate::homebrew_verify::check_case_collisions;
use crate::io::http::{DEFAULT_TIMEOUT, HttpGitHub};
use crate::io::{append_outputs, current_dir};

fn existing(checkout: &Path, formula: &FormulaConfig) -> Result<Existing, UpdateError> {
    let file = format!("{}.rb", formula.name);
    match read_beneath(
        checkout,
        &[FORMULA_DIRECTORY, &file],
        MAX_FORMULA_BYTES as u64,
    )? {
        None => Ok(Existing::Absent),
        Some(text) => Ok(Existing::classify(&text, formula)?),
    }
}

fn existing_cask(checkout: &Path, cask: &CaskConfig) -> Result<Existing, UpdateError> {
    let file = format!("{}.rb", cask.name);
    match read_beneath(checkout, &[CASK_DIRECTORY, &file], MAX_FORMULA_BYTES as u64)? {
        None => Ok(Existing::Absent),
        Some(text) => Ok(Existing::classify_cask(&text, cask)?),
    }
}

fn select_formulas<'a>(
    config: &'a HomebrewConfig,
    name: Option<&str>,
) -> Result<Vec<&'a FormulaConfig>, CiError> {
    let Some(name) = name else {
        return Ok(config.formulas.iter().collect());
    };
    config
        .formulas
        .iter()
        .find(|formula| formula.name.as_str() == name)
        .map(|formula| vec![formula])
        .ok_or_else(|| {
            CiError::new(format!(
                "formula {name} is not listed in {HOMEBREW_CONFIG_PATH}"
            ))
        })
}

fn select_casks<'a>(
    config: &'a HomebrewConfig,
    name: Option<&str>,
) -> Result<Vec<&'a CaskConfig>, CiError> {
    let Some(name) = name else {
        return Ok(config.casks.iter().collect());
    };
    config
        .casks
        .iter()
        .find(|cask| cask.name.as_str() == name)
        .map(|cask| vec![cask])
        .ok_or_else(|| {
            CiError::new(format!(
                "cask {name} is not listed in {HOMEBREW_CONFIG_PATH}"
            ))
        })
}

pub(super) fn update(args: &UpdateArgs) -> Result<String, CiError> {
    let formula_name = nonempty(args.formula.as_ref());
    let cask_name = nonempty(args.cask.as_ref());
    let tag = nonempty(args.tag.as_ref());
    if formula_name.is_some() && cask_name.is_some() {
        return Err(CiError::new("--formula and --cask cannot both be set"));
    }
    if tag.is_some() && formula_name.is_none() && cask_name.is_none() {
        return Err(CiError::new("--tag needs --formula or --cask"));
    }
    let checkout = current_dir()?;
    let paths = managed_paths(&checkout)?;
    check_case_collisions(paths.iter().map(String::as_str))
        .map_err(|error| CiError::new(error.to_string()))?;
    let config = read_config(&checkout)?;
    let (formulas, casks) = match (formula_name, cask_name) {
        (Some(name), None) => (select_formulas(&config, Some(name))?, Vec::new()),
        (None, Some(name)) => (Vec::new(), select_casks(&config, Some(name))?),
        (None, None) => (
            select_formulas(&config, None)?,
            select_casks(&config, None)?,
        ),
        (Some(_), Some(_)) => unreachable!(),
    };
    let environment = environment()?;
    let requested = args
        .candidate_dir
        .as_deref()
        .filter(|path| !path.as_os_str().is_empty());
    let candidate = resolve(requested, &checkout)?;
    let source = GitHubTapSource::new(HttpGitHub::new(
        environment.api.clone(),
        environment.token.clone(),
        DEFAULT_TIMEOUT,
    ));
    let verifier = GhVerifier::new(environment.gh_version.clone(), environment.token.clone());
    let mode = tag.map_or(UpdateMode::Schedule, UpdateMode::Dispatch);
    let mut state = UpdateState {
        checkout: &checkout,
        tap: &environment.tap,
        mode,
        source: &source,
        verifier: &verifier,
        candidate: &candidate,
        report: String::new(),
        failures: Vec::new(),
        changed: false,
    };
    state.run_formulas(&formulas);
    state.run_casks(&casks);
    append_outputs(&format!("any_changed={}\n", state.changed))?;
    print!("{}", state.report);
    if state.failures.is_empty() {
        Ok(String::new())
    } else {
        Err(CiError::new(state.failures.join("\n")))
    }
}

struct UpdateState<'a> {
    checkout: &'a Path,
    tap: &'a velnor_release::TapRepo,
    mode: UpdateMode<'a>,
    source: &'a GitHubTapSource,
    verifier: &'a GhVerifier,
    candidate: &'a Candidate,
    report: String,
    failures: Vec<String>,
    changed: bool,
}

impl UpdateState<'_> {
    fn run_formulas(&mut self, formulas: &[&FormulaConfig]) {
        for formula in formulas {
            let outcome = existing(self.checkout, formula).and_then(|existing| {
                update_formula(
                    formula,
                    self.tap,
                    self.mode,
                    &existing,
                    self.source,
                    self.verifier,
                    &Limits::RELEASE,
                )
            });
            match outcome.and_then(|done| {
                publish(
                    &formula.name,
                    &formula.source,
                    done,
                    &mut self.report,
                    |text| self.candidate.write(formula.name.as_str(), text),
                )
            }) {
                Ok(wrote) => self.changed |= wrote,
                Err(error) => self.failures.push(format!("{}: {error}", formula.name)),
            }
        }
    }

    fn run_casks(&mut self, casks: &[&CaskConfig]) {
        for cask in casks {
            let outcome = existing_cask(self.checkout, cask).and_then(|existing| {
                update_cask(
                    cask,
                    self.tap,
                    self.mode,
                    &existing,
                    self.source,
                    self.verifier,
                    &Limits::RELEASE,
                )
            });
            match outcome.and_then(|done| {
                publish(&cask.name, &cask.source, done, &mut self.report, |text| {
                    self.candidate.write_cask(cask.name.as_str(), text)
                })
            }) {
                Ok(wrote) => self.changed |= wrote,
                Err(error) => self.failures.push(format!("{}: {error}", cask.name)),
            }
        }
    }
}

fn publish(
    name: &FormulaName,
    source: &SourceRepo,
    done: crate::homebrew::UpdateReport,
    report: &mut String,
    write: impl FnOnce(&str) -> Result<(), CiError>,
) -> Result<bool, UpdateError> {
    for skip in &done.skips {
        let _ = writeln!(report, "{skip}");
    }
    match done.outcome {
        Outcome::Updated(updated) => {
            write(&updated.text)?;
            let _ = writeln!(report, "{name}: {}", updated.version);
            Ok(true)
        }
        Outcome::Unchanged => {
            let _ = writeln!(report, "{name}: unchanged");
            Ok(false)
        }
        Outcome::NoMatchingRelease => {
            let _ = writeln!(
                report,
                "{name}: no release of {source} matches its tag form"
            );
            Ok(false)
        }
        Outcome::SkippedMissingAsset { tag, asset } => {
            let _ = writeln!(report, "skip {name} {tag}: missing {asset}");
            Ok(false)
        }
        Outcome::Skipped => Ok(false),
    }
}
