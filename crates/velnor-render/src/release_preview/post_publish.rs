// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::HelperRelease;
use velnor_release::{PreviewPlan, ReleasePlan, TapPlan};

use super::jobs::{
    ON_DEFAULT_BRANCH, install_gh_isolated, preview_publish_concurrency, preview_status_step,
};
use crate::release_binaries::PUBLISH_TIMEOUT_MINUTES;
use crate::release_source::PUSHED_COMMIT;
use crate::release_steps::{expression, permissions, shell_word, variables};
use crate::release_tap::{Preflight, notify_steps, notify_timeout_minutes};
use crate::release_tools::isolation_env;
use crate::rules::{RenderedJob, RenderedStep};
use crate::steps::install_helper;

const PREVIEW_PUBLISHED: &str = "needs.preview-version.result == 'success' && (needs.preview-version.outputs.state == 'published' || (needs.publish-preview.result == 'success' && (needs.publish-preview.outputs.release_state == 'open' || needs.publish-preview.outputs.release_state == 'published')))";
const STATUS_IS_PUBLISHED: &str = "steps.status.outputs.state == 'published'";

fn after_publish() -> String {
    expression(&format!(
        "{ON_DEFAULT_BRANCH} && !cancelled() && {PREVIEW_PUBLISHED}"
    ))
}

fn require_settled_preview() -> RenderedStep {
    RenderedStep {
        name: "Require a published or superseded preview".to_owned(),
        env: variables(&[("STATE", "${{ steps.status.outputs.state }}")]),
        run: Some("test \"$STATE\" = published -o \"$STATE\" = superseded".to_owned()),
        ..RenderedStep::generated()
    }
}

pub(super) fn prune_job(
    plan: &ReleasePlan,
    preview: &PreviewPlan,
    helper: &HelperRelease,
    archives_csv: &str,
) -> RenderedJob {
    let tap_flag = plan
        .tap
        .as_ref()
        .map_or_default(|tap| format!(" --tap={}", shell_word(&tap.repo.to_string())));
    let prune_step = RenderedStep {
        name: "Prune the old previews".to_owned(),
        condition: Some(expression(STATUS_IS_PUBLISHED)),
        env: variables(&[
            ("GITHUB_TOKEN", "${{ github.token }}"),
            ("REPOSITORY", "${{ github.repository }}"),
            ("COMMIT", PUSHED_COMMIT),
        ]),
        run: Some(format!(
            "velnor-ci release prune-previews --repo=\"$REPOSITORY\" --keep={} --keep-tag=\"preview-$COMMIT\"{tap_flag}",
            preview.keep
        )),
        ..RenderedStep::generated()
    };
    let mut steps = vec![install_helper(helper)];
    steps.extend(install_gh_isolated());
    steps.extend([
        preview_status_step("Read the preview release again", archives_csv),
        require_settled_preview(),
        prune_step,
    ]);
    RenderedJob {
        id: "prune-previews".to_owned(),
        needs: vec!["preview-version".to_owned(), "publish-preview".to_owned()],
        condition: Some(after_publish()),
        permissions: permissions(&[("contents", "write"), ("attestations", "read")]),
        concurrency: Some(preview_publish_concurrency()),
        runs_on: plan.runners.hosted().to_owned(),
        timeout_minutes: PUBLISH_TIMEOUT_MINUTES,
        env: isolation_env(),
        steps,
        ..RenderedJob::default()
    }
}

pub(super) fn notify_tap_job(
    plan: &ReleasePlan,
    tap: &TapPlan,
    preview: &PreviewPlan,
    helper: &HelperRelease,
    archives_csv: &str,
) -> RenderedJob {
    let mut preflight = install_gh_isolated().to_vec();
    preflight.push(preview_status_step(
        "Read the preview release again",
        archives_csv,
    ));
    preflight.push(require_settled_preview());
    let tag = format!("preview-{PUSHED_COMMIT}");
    RenderedJob {
        id: "notify-tap".to_owned(),
        needs: vec!["preview-version".to_owned(), "publish-preview".to_owned()],
        condition: Some(after_publish()),
        environment: Some(crate::release::ENVIRONMENT.to_owned()),
        permissions: permissions(&[("contents", "read"), ("attestations", "read")]),
        runs_on: plan.runners.hosted().to_owned(),
        timeout_minutes: notify_timeout_minutes(&preview.tap_formulas, &preview.tap_casks),
        env: isolation_env(),
        steps: notify_steps(
            tap,
            helper,
            &preview.tap_formulas,
            &preview.tap_casks,
            &tag,
            Some(Preflight {
                steps: preflight,
                gate: STATUS_IS_PUBLISHED.to_owned(),
            }),
        ),
        ..RenderedJob::default()
    }
}
