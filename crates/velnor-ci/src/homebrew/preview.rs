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
use super::verify::{self, LocatedPreview, Lookup, Names, SUMS, attest, fetch_archives};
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

fn resolve_exact_tag(
    formula: &FormulaConfig,
    names: &Names,
    tag: &str,
    existing: &Existing,
    source: &dyn TapSource,
    verifier: &dyn AttestationVerifier,
    allow_skip_downgrade: bool,
) -> Result<ResolvedDispatch, UpdateError> {
    let release = requested_preview(formula, source, tag)?;
    let located = match verify::locate_preview(&release, names)? {
        Lookup::Found(located) => located,
        Lookup::Missing(asset) => {
            return Err(UpdateError::MissingAsset {
                tag: tag.to_owned(),
                asset,
            });
        }
    };
    let commit = resolved_commit(formula, source, tag)?;
    let default_branch = source.default_branch(&formula.source)?;
    let source_ref = format!("refs/heads/{default_branch}");
    let version = verify_version_asset(
        formula,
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
            formula,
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

fn finalize_preview(
    formula: &FormulaConfig,
    tap: &TapRepo,
    existing: &Existing,
    source: &dyn TapSource,
    verifier: &dyn AttestationVerifier,
    limits: &Limits,
    run: PreviewRun,
) -> Result<UpdateReport, UpdateError> {
    let PreviewRun {
        candidate,
        source_ref,
        skips,
    } = run;
    let source_ref = source_ref.as_str();
    let tag = candidate.release.tag_name.as_str();
    check_title(&candidate.release, &candidate.version)?;
    verify_commit_asset(
        formula,
        source,
        verifier,
        tag,
        candidate.located.commit,
        source_ref,
        &candidate.commit,
    )?;
    let sums_bytes = source.asset(&formula.source, candidate.located.sums, limits.sums)?;
    attest_asset(
        verifier,
        formula,
        SUMS,
        &sums_bytes,
        source_ref,
        &candidate.commit,
    )?;
    let fetched = fetch_archives(
        source,
        formula,
        &sums_bytes,
        &candidate.located.archives,
        limits,
    )?;
    attest(verifier, formula, &fetched, source_ref, &candidate.commit)?;
    verify::inspect(formula, &fetched, limits)?;
    let metadata = manifest::crate_metadata(
        source,
        &formula.source,
        &formula.manifest,
        &candidate.commit,
    )?;
    let archives: BTreeMap<_, _> = fetched
        .into_iter()
        .map(|archive| {
            (
                archive.target,
                Archive {
                    name: archive.name,
                    sha256: archive.sha256,
                },
            )
        })
        .collect();
    let version = FormulaVersion::Preview(candidate.version);
    let facts = ReleaseFacts {
        tag: tag.to_owned(),
        commit: candidate.commit.clone(),
        version: version.clone(),
        archives,
    };
    let text = render_formula(formula, tap, &facts, &metadata)?;
    let again = source.tag_commit(&formula.source, tag)?;
    if again != candidate.commit {
        return Err(UpdateError::TagMoved {
            tag: tag.to_owned(),
            first: candidate.commit,
            second: again,
        });
    }
    let outcome = match decide(existing, &text, formula, &version)? {
        Decision::Write => Outcome::Updated(Updated { text, version }),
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
    let names = verify::expand(formula, None)?;
    let run = match mode {
        UpdateMode::Schedule => match pick_schedule(formula, &names, source, verifier)? {
            SchedulePick::NoMatching => return Ok(UpdateReport::of(Outcome::NoMatchingRelease)),
            SchedulePick::AllSkipped(skips) => {
                return Ok(UpdateReport {
                    skips,
                    outcome: Outcome::Skipped,
                });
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
                formula,
                &names,
                tag,
                existing,
                source,
                verifier,
                matches!(mode, UpdateMode::Dispatch(_)),
            )?;
            if let Some(served) = resolved.skipped_existing {
                return Ok(UpdateReport {
                    skips: vec![format!(
                        "skip {} {tag}: the tap already serves {served}",
                        formula.name
                    )],
                    outcome: Outcome::Skipped,
                });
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
    };
    finalize_preview(formula, tap, existing, source, verifier, limits, run)
}
