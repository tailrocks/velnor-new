// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_release::homebrew::{Decision, Existing, decide, render_cask};
use velnor_release::{CaskConfig, Channel, HomebrewKind, TapRepo};

use super::archive::Limits;
use super::preview::{PreparedPreview, fetch_preview_release, finalize_preview_outcome};
use super::{
    AttestationVerifier, Outcome, PreparedStable, TapSource, UpdateError, UpdateMode, UpdateReport,
    Updated, cask_archive, manifest, prepare_stable,
};

pub fn update_cask(
    cask: &CaskConfig,
    tap: &TapRepo,
    mode: UpdateMode<'_>,
    existing: &Existing,
    source: &dyn TapSource,
    verifier: &dyn AttestationVerifier,
    limits: &Limits,
) -> Result<UpdateReport, UpdateError> {
    if cask.channel == Channel::Preview {
        return update_cask_preview(cask, tap, mode, existing, source, verifier, limits);
    }
    let prepared = match prepare_stable(cask, mode, source, verifier, limits)? {
        PreparedStable::Report(report) => return Ok(report),
        PreparedStable::Ready(ready) => ready,
    };
    cask_archive::inspect_cask(cask, &prepared.fetched, limits)?;
    let metadata = manifest::cask_metadata(source, &cask.source, &cask.metadata, &prepared.commit)?;
    let text = render_cask(cask, tap, &prepared.facts, &metadata)?;
    let again = source.tag_commit(&cask.source, &prepared.facts.tag)?;
    if again != prepared.commit {
        return Err(UpdateError::TagMoved {
            kind: HomebrewKind::Cask,
            tag: prepared.facts.tag,
            first: prepared.commit,
            second: again,
        });
    }
    Ok(UpdateReport::of(
        match decide(existing, &text, cask, &prepared.facts.version)? {
            Decision::Write => Outcome::Updated(Updated {
                text,
                version: prepared.facts.version,
            }),
            Decision::Unchanged => Outcome::Unchanged,
        },
    ))
}

fn update_cask_preview(
    cask: &CaskConfig,
    tap: &TapRepo,
    mode: UpdateMode<'_>,
    existing: &Existing,
    source: &dyn TapSource,
    verifier: &dyn AttestationVerifier,
    limits: &Limits,
) -> Result<UpdateReport, UpdateError> {
    match fetch_preview_release(cask, mode, existing, source, verifier, limits)? {
        PreparedPreview::Report(report) => Ok(report),
        PreparedPreview::Ready {
            skips,
            commit,
            fetched,
            facts,
        } => {
            cask_archive::inspect_cask(cask, &fetched, limits)?;
            let metadata = manifest::cask_metadata(source, &cask.source, &cask.metadata, &commit)?;
            let text = render_cask(cask, tap, &facts, &metadata)?;
            finalize_preview_outcome(cask, existing, source, commit, facts, text, skips)
        }
    }
}
