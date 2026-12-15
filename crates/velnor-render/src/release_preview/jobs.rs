// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{HelperRelease, PrivateSources};
use velnor_release::{BinaryPlan, BuildTools, ReleasePlan, ReleaseTarget, TAG_JOB_BASE_MINUTES};

use crate::release_assets::{COMMIT_FILE, published_files};
use crate::release_attest::{GH_VERSION, provenance};
use crate::release_binaries::{
    BUILD_TIMEOUT_MINUTES, DIST, PUBLISH_TIMEOUT_MINUTES, SUMS_FILE, build_id, build_permissions,
    build_steps, download, upload,
};
use crate::release_context::{BuildContext, Private, private_mbx_store};
use crate::release_family::{metadata_steps, version_files};
use crate::release_family_publish::artifact_downloads;
use crate::release_source::PUSHED_COMMIT;
use crate::release_steps::{
    checkout, expression, install_tool, permissions, shell_word, variables,
};
use crate::release_tools::{ISOLATION, install_mise_binary, isolation_env};
use crate::rules::{RenderedConcurrency, RenderedJob, RenderedStep, Trust, Value};
use crate::steps::install_helper;

pub(super) const VERSION_FILE: &str = "VERSION";
const PREVIEW_SUMS_ARTIFACT: &str = "preview-sums";
pub(super) const ON_DEFAULT_BRANCH: &str =
    "github.ref == format('refs/heads/{0}', github.event.repository.default_branch)";
const STATE_IS_OPEN: &str = "needs.preview-version.outputs.state == 'open'";
const STATUS_IS_OPEN: &str = "${{ steps.status.outputs.state == 'open' }}";

pub(super) fn archive_names(plan: &ReleasePlan) -> Vec<String> {
    plan.binaries
        .iter()
        .flat_map(|binary| {
            binary
                .platforms
                .iter()
                .flat_map(|platform| published_files(binary, *platform))
        })
        .chain(plan.assets.iter().map(|asset| asset.file_name().to_owned()))
        .collect()
}

pub(super) fn after_version() -> String {
    expression(&format!("{ON_DEFAULT_BRANCH} && {STATE_IS_OPEN}"))
}

fn branch_guard() -> RenderedStep {
    RenderedStep {
        name: "Check the branch".to_owned(),
        env: variables(&[(
            "EXPECTED_REF",
            "${{ format('refs/heads/{0}', github.event.repository.default_branch) }}",
        )]),
        run: Some("test \"$GITHUB_REF\" = \"$EXPECTED_REF\"".to_owned()),
        ..RenderedStep::generated()
    }
}

pub(super) fn attempt_guard() -> RenderedStep {
    RenderedStep {
        name: "Check the attempt (rerun all jobs if this fails)".to_owned(),
        env: variables(&[(
            "EXPECTED_ATTEMPT",
            "${{ needs.preview-version.outputs.attempt }}",
        )]),
        run: Some("test \"$GITHUB_RUN_ATTEMPT\" = \"$EXPECTED_ATTEMPT\"".to_owned()),
        ..RenderedStep::generated()
    }
}

pub(super) fn install_gh_isolated() -> [RenderedStep; 2] {
    [
        install_mise_binary(),
        RenderedStep::command(
            format!("Install gh@{GH_VERSION}"),
            format!("mise {ISOLATION} install gh@{GH_VERSION}"),
            Trust::Generated,
        ),
    ]
}

pub(super) fn preview_status_step(name: &str, archives_csv: &str) -> RenderedStep {
    let mut env = variables(&[
        ("GITHUB_TOKEN", "${{ github.token }}"),
        ("REPOSITORY", "${{ github.repository }}"),
        ("COMMIT", PUSHED_COMMIT),
    ]);
    env.push((
        "VELNOR_GH_VERSION".to_owned(),
        Value::Text(GH_VERSION.to_owned()),
    ));
    env.push((
        "PREVIEW_ARCHIVES".to_owned(),
        Value::Text(archives_csv.to_owned()),
    ));
    RenderedStep {
        id: Some("status".to_owned()),
        name: name.to_owned(),
        env,
        run: Some(
            "velnor-ci release preview-status --repo=\"$REPOSITORY\" --commit=\"$COMMIT\" --archive=\"$PREVIEW_ARCHIVES\""
                .to_owned(),
        ),
        ..RenderedStep::generated()
    }
}

pub(super) fn preview_publish_concurrency() -> RenderedConcurrency {
    RenderedConcurrency {
        group: "preview-publish".to_owned(),
        cancel_in_progress: false,
        queue: Some("max".to_owned()),
    }
}

pub(super) fn version_job(
    plan: &ReleasePlan,
    helper: &HelperRelease,
    tools: Option<&BuildTools>,
    archives_csv: &str,
) -> RenderedJob {
    let open = |step: RenderedStep| RenderedStep {
        condition: Some(STATUS_IS_OPEN.to_owned()),
        ..step
    };
    let mut steps = vec![branch_guard(), install_helper(helper)];
    steps.extend(install_gh_isolated());
    steps.extend([
        preview_status_step("Read the preview release", archives_csv),
        open(checkout(PUSHED_COMMIT, 0)),
    ]);
    if plan.mbx {
        steps.push(open(private_mbx_store("preview-version")));
    }
    steps.extend(
        metadata_steps(plan, tools, plan.runners.hosted(), false)
            .into_iter()
            .map(open),
    );
    steps.push(open(compute_version_step(plan)));
    RenderedJob {
        id: "preview-version".to_owned(),
        condition: Some(expression(ON_DEFAULT_BRANCH)),
        permissions: permissions(&[("contents", "read"), ("attestations", "read")]),
        outputs: [
            ("version", "${{ steps.version.outputs.version }}"),
            ("state", "${{ steps.status.outputs.state }}"),
            ("attempt", "${{ github.run_attempt }}"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect(),
        runs_on: plan.runners.hosted().to_owned(),
        timeout_minutes: TAG_JOB_BASE_MINUTES,
        env: isolation_env(),
        steps,
        ..RenderedJob::default()
    }
}

fn compute_version_step(plan: &ReleasePlan) -> RenderedStep {
    let mut args = vec!["--commit=\"$COMMIT\"".to_owned()];
    args.extend(
        plan.binaries
            .iter()
            .map(|binary| format!("--package={}", shell_word(&binary.package))),
    );
    args.extend(version_files(plan));
    RenderedStep {
        id: Some("version".to_owned()),
        name: "Compute the preview version".to_owned(),
        env: variables(&[("COMMIT", PUSHED_COMMIT)]),
        run: Some(format!(
            "velnor-ci release preview-version {}",
            args.join(" ")
        )),
        ..RenderedStep::generated()
    }
}

pub(super) fn build_job(
    binary: &BinaryPlan,
    platform: ReleaseTarget,
    plan: &ReleasePlan,
    helper: &HelperRelease,
    private: Option<&PrivateSources>,
    tools: &BuildTools,
) -> RenderedJob {
    let runner = binary.runner(platform, plan.runners);
    let same_commit = RenderedStep {
        env: variables(&[
            ("PUSHED", PUSHED_COMMIT),
            ("CHECKED_OUT", "${{ steps.source.outputs.commit }}"),
        ]),
        ..RenderedStep::command(
            "Check that the checkout is the pushed commit".to_owned(),
            "test -n \"$PUSHED\" -a \"$CHECKED_OUT\" = \"$PUSHED\"".to_owned(),
            Trust::Generated,
        )
    };
    let mut steps = vec![attempt_guard()];
    steps.extend(build_steps(
        binary,
        platform,
        BuildContext {
            source: PUSHED_COMMIT,
            same_commit,
            tag: "",
            private: private.map(|sources| Private { helper, sources }),
            helper,
            mbx: plan.mbx,
            tools,
            runner,
        },
    ));
    RenderedJob {
        id: build_id(&binary.package, platform),
        needs: vec!["preview-version".to_owned()],
        condition: Some(after_version()),
        permissions: build_permissions(private),
        runs_on: runner.to_owned(),
        timeout_minutes: BUILD_TIMEOUT_MINUTES,
        env: isolation_env(),
        steps,
        ..RenderedJob::default()
    }
}

pub(super) fn sums_job(plan: &ReleasePlan, mut build_ids: Vec<String>) -> RenderedJob {
    build_ids.push("preview-version".to_owned());
    let mut steps = vec![attempt_guard()];
    steps.extend(artifact_downloads(plan));
    let extra: Vec<String> = plan
        .assets
        .iter()
        .map(velnor_release::AssetPlan::file_name)
        .filter(|name| !name.ends_with(".tar.gz"))
        .map(shell_word)
        .collect();
    let sums_command = if extra.is_empty() {
        format!("sha256sum -- *.tar.gz {COMMIT_FILE} {VERSION_FILE} > {SUMS_FILE}")
    } else {
        format!(
            "sha256sum -- *.tar.gz {} {COMMIT_FILE} {VERSION_FILE} > {SUMS_FILE}",
            extra.join(" ")
        )
    };
    steps.extend([
        RenderedStep {
            working_directory: Some(DIST.to_owned()),
            env: variables(&[("COMMIT", PUSHED_COMMIT)]),
            ..RenderedStep::command(
                "Record the commit of the preview".to_owned(),
                "echo \"$COMMIT\" > COMMIT".to_owned(),
                Trust::Generated,
            )
        },
        RenderedStep {
            working_directory: Some(DIST.to_owned()),
            env: variables(&[("VERSION", "${{ needs.preview-version.outputs.version }}")]),
            ..RenderedStep::command(
                "Record the version of the preview".to_owned(),
                "echo \"$VERSION\" > VERSION".to_owned(),
                Trust::Generated,
            )
        },
        RenderedStep {
            working_directory: Some(DIST.to_owned()),
            ..RenderedStep::command(
                "Write SHA256SUMS".to_owned(),
                sums_command,
                Trust::Generated,
            )
        },
        provenance("Attest the build provenance of the preview".to_owned()),
        upload(
            PREVIEW_SUMS_ARTIFACT.to_owned(),
            format!("{DIST}/{SUMS_FILE}\n{DIST}/{COMMIT_FILE}\n{DIST}/{VERSION_FILE}"),
        ),
    ]);
    RenderedJob {
        id: "sums-preview".to_owned(),
        needs: build_ids,
        condition: Some(after_version()),
        permissions: permissions(&[("attestations", "write"), ("id-token", "write")]),
        runs_on: plan.runners.hosted().to_owned(),
        timeout_minutes: PUBLISH_TIMEOUT_MINUTES,
        steps,
        ..RenderedJob::default()
    }
}

pub(super) fn publish_job(
    plan: &ReleasePlan,
    helper: &HelperRelease,
    archives_csv: &str,
    files_csv: &str,
) -> RenderedJob {
    let mut preview_env = variables(&[
        ("GITHUB_TOKEN", "${{ github.token }}"),
        ("REPOSITORY", "${{ github.repository }}"),
        ("COMMIT", PUSHED_COMMIT),
        ("VERSION", "${{ needs.preview-version.outputs.version }}"),
    ]);
    preview_env.push((
        "VELNOR_GH_VERSION".to_owned(),
        Value::Text(GH_VERSION.to_owned()),
    ));
    preview_env.push((
        "PREVIEW_ARCHIVES".to_owned(),
        Value::Text(archives_csv.to_owned()),
    ));
    let mut publish_env = variables(&[
        ("GITHUB_TOKEN", "${{ github.token }}"),
        ("REPOSITORY", "${{ github.repository }}"),
        ("TAG", "preview-${{ github.sha }}"),
    ]);
    publish_env.push((
        "PREVIEW_FILES".to_owned(),
        Value::Text(files_csv.to_owned()),
    ));
    let mut steps = vec![
        attempt_guard(),
        install_helper(helper),
        install_tool(&format!("gh@{GH_VERSION}")),
    ];
    steps.extend(artifact_downloads(plan));
    steps.extend([
        download(PREVIEW_SUMS_ARTIFACT.to_owned()),
        RenderedStep {
            id: Some("preview".to_owned()),
            name: "Open the preview release".to_owned(),
            env: preview_env,
            run: Some(
                "velnor-ci release preview-tag --repo=\"$REPOSITORY\" --commit=\"$COMMIT\" --version=\"$VERSION\" --archive=\"$PREVIEW_ARCHIVES\""
                    .to_owned(),
            ),
            ..RenderedStep::generated()
        },
        RenderedStep {
            name: "Publish the preview release".to_owned(),
            condition: Some("${{ steps.preview.outputs.state == 'open' }}".to_owned()),
            env: publish_env,
            run: Some(
                "velnor-ci release publish --repo=\"$REPOSITORY\" --tag=\"$TAG\" --app=github-actions --dir=dist \"$PREVIEW_FILES\""
                    .to_owned(),
            ),
            ..RenderedStep::generated()
        },
    ]);
    RenderedJob {
        id: "publish-preview".to_owned(),
        needs: vec!["sums-preview".to_owned(), "preview-version".to_owned()],
        condition: Some(after_version()),
        permissions: permissions(&[("contents", "write"), ("attestations", "read")]),
        concurrency: Some(preview_publish_concurrency()),
        outputs: vec![(
            "release_state".to_owned(),
            "${{ steps.preview.outputs.state }}".to_owned(),
        )],
        runs_on: plan.runners.hosted().to_owned(),
        timeout_minutes: PUBLISH_TIMEOUT_MINUTES,
        steps,
        ..RenderedJob::default()
    }
}
