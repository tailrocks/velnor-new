// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt::Write;

use velnor_model::{ImageConfig, ImageCredential, ImageHost, PinnedImage};

use crate::image::{Events, IMAGE_ENVIRONMENT, ImageBuild, ImageWorkflow};
use crate::image_after_ci::after_gate;
use crate::image_build::{
    ARTIFACT_RETENTION_DAYS, LIVE_OUTPUT, artifact, job_id, labels, setup_buildx, staged,
};
use crate::image_gate::GATE_JOB;
use crate::image_publish::{
    DIGEST_OUTPUT, PUBLISH_TIMEOUT_MINUTES, PUSH_STEP, ghcr_preflight, host_guard, hub_pull_login,
    preflight, private_hub, registry_scopes, report, restore_modes, sparse_checkout,
};
use crate::image_stage::verify_step;
use crate::install_steps::install_helper;
use crate::pinned_actions::DOCKER_BUILD_PUSH;
use crate::release_binaries::{download_to, upload};
use crate::release_steps::{expression, permissions, shell_word};
use crate::rules::{RenderedConcurrency, RenderedJob, RenderedStep, Trust, Value};

const SEAL_STEP: &str = "seal";
const OCI_ARCHIVE_EXPR: &str = "${{ runner.temp }}/oci.tar";
const OCI_DOWNLOAD_DIR_EXPR: &str = "${{ runner.temp }}/oci";
const OCI_DOWNLOAD_ARCHIVE: &str = "\"$RUNNER_TEMP/oci/oci.tar\"";

pub(crate) fn oci_artifact(image: &ImageConfig, pinned: bool) -> String {
    if pinned {
        format!("oci-pinned-{}", image.name)
    } else {
        format!("oci-image-{}", image.name)
    }
}

pub(crate) fn oci_upload(name: String) -> RenderedStep {
    let mut step = upload(name, OCI_ARCHIVE_EXPR.to_owned());
    for (key, value) in &mut step.with {
        if key == "retention-days" {
            *value = Value::Int(ARTIFACT_RETENTION_DAYS);
        }
    }
    step
}

pub(crate) fn oci_download(name: String) -> RenderedStep {
    download_to(name, OCI_DOWNLOAD_DIR_EXPR)
}

pub(crate) fn build_oci_step(image: &ImageConfig, pin: Option<&PinnedImage>) -> RenderedStep {
    let attested = image.attestations;
    let provenance = if attested {
        Value::Text("mode=max".to_owned())
    } else {
        Value::Bool(false)
    };
    let label_value = match pin {
        Some(pin) => Value::Expr(format!(
            "org.opencontainers.image.source=${{{{ github.server_url }}}}/${{{{ github.repository }}}}\norg.opencontainers.image.revision={}\nio.velnor.compile-checkout={}\nio.velnor.source-tree={}",
            pin.source_sha, pin.checkout_sha, pin.tree_sha
        )),
        None => labels(),
    };
    RenderedStep {
        with: vec![
            ("context".to_owned(), Value::Text(image.context.clone())),
            ("file".to_owned(), Value::Text(image.dockerfile.clone())),
            (
                "platforms".to_owned(),
                Value::Text("linux/amd64".to_owned()),
            ),
            ("push".to_owned(), Value::Bool(false)),
            (
                "outputs".to_owned(),
                Value::Expr(format!("type=oci,dest={OCI_ARCHIVE_EXPR}")),
            ),
            ("provenance".to_owned(), provenance),
            ("sbom".to_owned(), Value::Bool(attested)),
            ("labels".to_owned(), label_value),
        ],
        ..DOCKER_BUILD_PUSH.step(
            format!("Build the {} OCI archive", image.name),
            Trust::Configured,
        )
    }
}

fn commit_env(pin: Option<&PinnedImage>) -> Value {
    match pin {
        Some(pin) => Value::Text(pin.source_sha.clone()),
        None => Value::Expr("${{ github.sha }}".to_owned()),
    }
}

fn dockerhub_credentials(image: &ImageConfig) -> Option<(&ImageCredential, &ImageCredential)> {
    image.registries.iter().find_map(|registry| {
        (registry.host == ImageHost::DockerHub)
            .then_some((registry.username.as_ref()?, registry.token.as_ref()?))
    })
}

pub(crate) fn seal_step(image: &ImageConfig, pin: Option<&PinnedImage>) -> RenderedStep {
    let flags = if image.attestations {
        " --attestations"
    } else {
        ""
    };
    RenderedStep {
        id: Some(SEAL_STEP.to_owned()),
        env: vec![("COMMIT".to_owned(), commit_env(pin))],
        ..RenderedStep::command(
            "Seal and validate the OCI archive".to_owned(),
            format!(
                "velnor-ci image seal --archive {OCI_DOWNLOAD_ARCHIVE} --revision \"$COMMIT\"{flags}"
            ),
            Trust::Generated,
        )
    }
}

pub(crate) fn push_oci_step(image: &ImageConfig, pin: Option<&PinnedImage>) -> RenderedStep {
    let mut env = vec![
        (
            "ARCHIVE_SHA256".to_owned(),
            Value::Expr(format!(
                "${{{{ steps.{SEAL_STEP}.outputs.archive-sha256 }}}}"
            )),
        ),
        ("COMMIT".to_owned(), commit_env(pin)),
    ];
    if image
        .registries
        .iter()
        .any(|registry| registry.host == ImageHost::Ghcr)
    {
        env.extend([
            (
                "GITHUB_ACTOR".to_owned(),
                Value::Expr("${{ github.actor }}".to_owned()),
            ),
            (
                "GITHUB_TOKEN".to_owned(),
                Value::Expr("${{ github.token }}".to_owned()),
            ),
        ]);
    }
    if let Some((username, token)) = dockerhub_credentials(image) {
        env.extend([
            (
                "VELNOR_HUB_USERNAME".to_owned(),
                Value::Expr(username.expression()),
            ),
            (
                "VELNOR_HUB_TOKEN".to_owned(),
                Value::Expr(token.expression()),
            ),
        ]);
    }
    let flags = if image.attestations {
        " --attestations"
    } else {
        ""
    };
    let mut targets = String::new();
    for registry in &image.registries {
        let _ = write!(targets, " --image {}", shell_word(&registry.reference()));
    }
    RenderedStep {
        id: Some(PUSH_STEP.to_owned()),
        env,
        ..RenderedStep::command(
            format!("Push the {} OCI archive", image.name),
            format!(
                "velnor-ci image push-oci --archive {OCI_DOWNLOAD_ARCHIVE} --archive-sha256 \"$ARCHIVE_SHA256\" --revision \"$COMMIT\" --tag \"sha-$COMMIT\"{flags}{targets}"
            ),
            Trust::Generated,
        )
    }
}

pub(crate) fn oci_job(
    workflow: &ImageWorkflow<'_>,
    build: &ImageBuild<'_>,
    compile: &str,
    events: &Events<'_>,
) -> RenderedJob {
    let image = build.image;
    let mut steps = host_guard();
    steps.extend([
        sparse_checkout(image),
        install_helper(workflow.helper),
        download_to(artifact(image), &staged(image)),
        verify_step(compile, image),
        restore_modes(image),
    ]);
    steps.extend(hub_pull_login(image));
    steps.extend([
        setup_buildx(),
        build_oci_step(image, None),
        oci_upload(oci_artifact(image, false)),
    ]);
    RenderedJob {
        concurrency: Some(RenderedConcurrency {
            group: format!("{}-${{{{ github.sha }}}}", job_id(image, "oci")),
            cancel_in_progress: true,
            queue: None,
        }),
        id: job_id(image, "oci"),
        needs: vec![compile.to_owned()],
        condition: Some(expression(&format!(
            "{}{}{}",
            if workflow.woken() {
                String::new()
            } else {
                format!("needs.{compile}.outputs.{LIVE_OUTPUT} == 'true' && ")
            },
            events.branch_push(),
            if image.pinned.is_some() {
                " && false"
            } else {
                ""
            }
        ))),
        permissions: permissions(&[("contents", "read")]),
        runs_on: workflow.runner.to_string(),
        timeout_minutes: PUBLISH_TIMEOUT_MINUTES,
        steps,
        ..RenderedJob::default()
    }
}

pub(crate) fn oci_publish_job(
    workflow: &ImageWorkflow<'_>,
    build: &ImageBuild<'_>,
    events: &Events<'_>,
) -> RenderedJob {
    let image = build.image;
    let hub = private_hub(image);
    let mut steps = host_guard();
    steps.extend([
        install_helper(workflow.helper),
        oci_download(oci_artifact(image, false)),
    ]);
    steps.extend(hub.as_ref().map(preflight));
    steps.extend(
        image
            .registries
            .iter()
            .filter(|registry| registry.host == ImageHost::Ghcr)
            .map(ghcr_preflight),
    );
    steps.extend([seal_step(image, None), push_oci_step(image, None)]);
    for registry in &image.registries {
        steps.extend(report(registry));
    }
    RenderedJob {
        concurrency: Some(RenderedConcurrency {
            group: format!("{}-${{{{ github.sha }}}}", job_id(image, "publish")),
            cancel_in_progress: false,
            queue: None,
        }),
        id: job_id(image, "publish"),
        outputs: vec![(
            DIGEST_OUTPUT.to_owned(),
            format!("${{{{ steps.{PUSH_STEP}.outputs.digest }}}}"),
        )],
        needs: vec![job_id(image, "oci"), GATE_JOB.to_owned()],
        condition: Some(expression(&format!(
            "{}needs.{GATE_JOB}.outputs.ready == 'true' && {}{}",
            after_gate(workflow, &[job_id(image, "oci")]),
            events.branch_push(),
            if image.pinned.is_some() {
                " && false"
            } else {
                ""
            }
        ))),
        environment: Some(IMAGE_ENVIRONMENT.to_owned()),
        permissions: registry_scopes(image),
        runs_on: workflow.publish_runner(build),
        timeout_minutes: PUBLISH_TIMEOUT_MINUTES,
        steps,
        ..RenderedJob::default()
    }
}
