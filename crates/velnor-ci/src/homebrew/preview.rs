// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use velnor_release::homebrew::{
    Archive, Decision, Existing, FormulaVersion, ReleaseFacts, compare_formula_versions, decide,
    render_formula,
};
use velnor_release::{Channel, FormulaConfig, PreviewVersion, TapRepo};

use super::archive::Limits;
use super::manifest;
use super::preview_select::{
    SchedulePick, SelectedCandidate, attest_asset, check_title, pick_schedule, requested_preview,
    resolved_commit, verify_commit_asset, verify_version_asset,
};
use super::target::{HomebrewSpec, spec_channel, spec_name};
use super::verify::{self, Fetched, LocatedPreview, Lookup, Names, SUMS, attest, fetch_archives};
use super::{
    ApiRelease, AttestationVerifier, Outcome, TapSource, UpdateError, UpdateMode, UpdateReport,
    Updated,
};

struct ResolvedDispatch {
    release: ApiRelease,
    located: LocatedPreview,
    commit: String,
    version: PreviewVersion,
    source_ref: String,
    skipped_existing: Option<FormulaVersion>,
}

fn resolve_exact_tag<T: HomebrewSpec + ?Sized>(
    spec: &T,
    names: &Names,
    tag: &str,
    existing: &Existing,
    source: &dyn TapSource,
    verifier: &dyn AttestationVerifier,
    allow_skip_downgrade: bool,
) -> Result<ResolvedDispatch, UpdateError> {
    let release = requested_preview(spec, source, tag)?;
    let located = match verify::locate_preview(&release, names)? {
        Lookup::Found(located) => located,
        Lookup::Missing(asset) => {
            return Err(UpdateError::MissingAsset {
                tag: tag.to_owned(),
                asset,
            });
        }
    };
    let commit = resolved_commit(spec, source, tag)?;
    let default_branch = source.default_branch(spec.source_repo())?;
    let source_ref = format!("refs/heads/{default_branch}");
    let version = verify_version_asset(
        spec,
        source,
        verifier,
        tag,
        located.version,
        &source_ref,
        &commit,
    )?;
    check_title(&release, &version)?;
    let skipped_existing = if allow_skip_downgrade
        && let Existing::Present(existing_id, _) = existing
        && existing_id.channel == Channel::Preview
        && compare_formula_versions(
            spec,
            &existing_id.identity.version,
            &FormulaVersion::Preview(version.clone()),
        )? == std::cmp::Ordering::Greater
    {
        Some(existing_id.identity.version.clone())
    } else {
        None
    };
    Ok(ResolvedDispatch {
        release,
        located,
        commit,
        version,
        source_ref,
        skipped_existing,
    })
}

struct PreviewRun {
    candidate: SelectedCandidate,
    source_ref: String,
    skips: Vec<String>,
}

pub(super) enum PreparedPreview {
    Report(UpdateReport),
    Ready {
        skips: Vec<String>,
        commit: String,
        fetched: Vec<Fetched>,
        facts: ReleaseFacts,
    },
}

enum RunChoice {
    Report(UpdateReport),
    Run(PreviewRun),
}

fn select_preview_run<T: HomebrewSpec + ?Sized>(
    spec: &T,
    names: &Names,
    mode: UpdateMode<'_>,
    existing: &Existing,
    source: &dyn TapSource,
    verifier: &dyn AttestationVerifier,
) -> Result<RunChoice, UpdateError> {
    Ok(RunChoice::Run(match mode {
        UpdateMode::Schedule => match pick_schedule(spec, names, source, verifier)? {
            SchedulePick::NoMatching => {
                return Ok(RunChoice::Report(UpdateReport::of(
                    Outcome::NoMatchingRelease,
                )));
            }
            SchedulePick::AllSkipped(skips) => {
                return Ok(RunChoice::Report(UpdateReport {
                    skips,
                    outcome: Outcome::Skipped,
                }));
            }
            SchedulePick::Selected {
                skips,
                winner,
                source_ref,
            } => PreviewRun {
                candidate: *winner,
                source_ref,
                skips,
            },
        },
        UpdateMode::Dispatch(tag) | UpdateMode::Verify(tag) => {
            let resolved = resolve_exact_tag(
                spec,
                names,
                tag,
                existing,
                source,
                verifier,
                matches!(mode, UpdateMode::Dispatch(_)),
            )?;
            if let Some(served) = resolved.skipped_existing {
                return Ok(RunChoice::Report(UpdateReport {
                    skips: vec![format!(
                        "skip {} {tag}: the tap already serves {served}",
                        spec_name(spec)
                    )],
                    outcome: Outcome::Skipped,
                }));
            }
            PreviewRun {
                candidate: SelectedCandidate {
                    release: resolved.release,
                    located: resolved.located,
                    commit: resolved.commit,
                    version: resolved.version,
                },
                source_ref: resolved.source_ref,
                skips: Vec::new(),
            }
        }
    }))
}

pub(super) fn fetch_preview_release<T: HomebrewSpec + ?Sized>(
    spec: &T,
    mode: UpdateMode<'_>,
    existing: &Existing,
    source: &dyn TapSource,
    verifier: &dyn AttestationVerifier,
    limits: &Limits,
) -> Result<PreparedPreview, UpdateError> {
    let names = verify::expand(spec, None)?;
    let run = match select_preview_run(spec, &names, mode, existing, source, verifier)? {
        RunChoice::Report(report) => return Ok(PreparedPreview::Report(report)),
        RunChoice::Run(run) => run,
    };
    let PreviewRun {
        candidate,
        source_ref,
        skips,
    } = run;
    let source_ref = source_ref.as_str();
    let tag = candidate.release.tag_name.as_str();
    check_title(&candidate.release, &candidate.version)?;
    verify_commit_asset(
        spec,
        source,
        verifier,
        tag,
        candidate.located.commit,
        source_ref,
        &candidate.commit,
    )?;
    let sums_bytes = source.asset(spec.source_repo(), candidate.located.sums, limits.sums)?;
    attest_asset(
        verifier,
        spec,
        SUMS,
        &sums_bytes,
        source_ref,
        &candidate.commit,
    )?;
    let fetched = fetch_archives(
        source,
        spec,
        &sums_bytes,
        &candidate.located.archives,
        limits,
    )?;
    attest(verifier, spec, &fetched, source_ref, &candidate.commit)?;
    let archives: BTreeMap<_, _> = fetched
        .iter()
        .map(|archive| {
            (
                archive.target,
                Archive {
                    name: archive.name.clone(),
                    sha256: archive.sha256.clone(),
                },
            )
        })
        .collect();
    let version = FormulaVersion::Preview(candidate.version);
    let facts = ReleaseFacts {
        tag: tag.to_owned(),
        commit: candidate.commit.clone(),
        version,
        archives,
    };
    Ok(PreparedPreview::Ready {
        skips,
        commit: candidate.commit,
        fetched,
        facts,
    })
}

pub(super) fn finalize_preview_outcome<T: HomebrewSpec + ?Sized>(
    spec: &T,
    existing: &Existing,
    source: &dyn TapSource,
    commit: String,
    facts: ReleaseFacts,
    text: String,
    skips: Vec<String>,
) -> Result<UpdateReport, UpdateError> {
    let again = source.tag_commit(spec.source_repo(), &facts.tag)?;
    if again != commit {
        return Err(UpdateError::TagMoved {
            kind: spec.target_kind(),
            tag: facts.tag,
            first: commit,
            second: again,
        });
    }
    let outcome = match decide(existing, &text, spec, &facts.version)? {
        Decision::Write => Outcome::Updated(Updated {
            text,
            version: facts.version,
        }),
        Decision::Unchanged => Outcome::Unchanged,
    };
    Ok(UpdateReport { skips, outcome })
}

pub(super) fn update_preview(
    formula: &FormulaConfig,
    tap: &TapRepo,
    mode: UpdateMode<'_>,
    existing: &Existing,
    source: &dyn TapSource,
    verifier: &dyn AttestationVerifier,
    limits: &Limits,
) -> Result<UpdateReport, UpdateError> {
    let _ = spec_channel(formula);
    match fetch_preview_release(formula, mode, existing, source, verifier, limits)? {
        PreparedPreview::Report(report) => Ok(report),
        PreparedPreview::Ready {
            skips,
            commit,
            fetched,
            facts,
        } => {
            verify::inspect(formula, &fetched, limits)?;
            let metadata =
                manifest::crate_metadata(source, &formula.source, &formula.manifest, &commit)?;
            let text = render_formula(formula, tap, &facts, &metadata)?;
            finalize_preview_outcome(formula, existing, source, commit, facts, text, skips)
        }
    }
}
