// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{ImageConfig, ImageHost, ImageRegistry, PinnedImage};

use crate::image::{Events, IMAGE_ENVIRONMENT, ImageBuild, ImageWorkflow};
use crate::image_after_ci::after_gate;
use crate::image_build::{ARTIFACT_RETENTION_DAYS, artifact, job_id, setup_buildx, staged};
use crate::image_gate::GATE_JOB;
use crate::image_oci::{
    build_oci_step, oci_artifact, oci_download, oci_upload, push_oci_step, seal_step,
};
use crate::image_publish::{
    DIGEST_OUTPUT, PUBLISH_TIMEOUT_MINUTES, PUSH_STEP, ghcr_preflight, host_guard, hub_pull_login,
    logins, preflight, private_hub, private_source_guard, push, registry_scopes, restore_modes,
    sparse_checkout, tip,
};
use crate::install_steps::install_helper;
use crate::release_binaries::{download_to, upload};
use crate::release_steps::{expression, permissions, shell_word, variables};
use crate::rules::{RenderedConcurrency, RenderedJob, RenderedStep, Trust, Value};

pub(crate) fn pinned_jobs(
    workflow: &ImageWorkflow<'_>,
    build: &ImageBuild<'_>,
    compile: &str,
    events: &Events<'_>,
    split_oci: bool,
) -> Vec<RenderedJob> {
    let Some(pin) = &build.image.pinned else {
        return Vec::new();
    };
    let mut jobs = vec![pinned_verify_job(workflow, build, pin, compile, events)];
    if split_oci {
        jobs.push(pinned_oci_job(workflow, build, pin, events));
        jobs.push(pinned_oci_publish_job(workflow, build, pin, events));
    } else {
        jobs.push(pinned_publish_job(workflow, build, pin, events));
    }
    jobs
}

pub(crate) fn pinned_verify_job(
    workflow: &ImageWorkflow<'_>,
    build: &ImageBuild<'_>,
    pin: &PinnedImage,
    compile: &str,
    events: &Events<'_>,
) -> RenderedJob {
    let image = build.image;
    let binary = image.bins.first().map_or("", String::as_str);
    let mut steps = host_guard();
    steps.extend(private_source_guard());
    steps.extend([
        install_helper(workflow.helper),
        tip("pinned-tip", None),
        RenderedStep {
            condition: Some(expression("steps.pinned-tip.outputs.ready != 'true'")),
            ..RenderedStep::command(
                "Refuse a superseded publication workflow".to_owned(),
                "false".to_owned(),
                Trust::Generated,
            )
        },
    ]);
    steps.push(RenderedStep {
        env: variables(&[("GITHUB_TOKEN", "${{ github.token }}"), ("REPOSITORY", "${{ github.repository }}")]),
        ..RenderedStep::command(
            "Verify the pinned reviewed artifact".to_owned(),
            format!("velnor-ci image verify-pinned --repo=\"$REPOSITORY\" --source-sha={} --checkout-sha={} --tree-sha={} --pull-request={} --image-run-id={} --ci-run-id={} --artifact-id={} --artifact-name={} --archive-sha256={} --binary={} --binary-sha256={} --image-workflow=.github/workflows/image.yml --ci-workflow=.github/workflows/ci.yml --image-attempt=1 --ci-attempt=1 --image-build-job={} --image-check-job={} --required-job={} --out=\"$RUNNER_TEMP/pinned-stage\"",
                pin.source_sha, pin.checkout_sha, pin.tree_sha, pin.pull_request, pin.image_run, pin.ci_run, pin.artifact_id,
                shell_word(&artifact(image)), pin.artifact_sha256, shell_word(binary), pin.binary_sha256,
                shell_word(compile), shell_word(&job_id(image, "check")), shell_word(workflow.required_check)),
            Trust::Generated,
        )
    });
    let mut staged_artifact = upload(
        format!("pinned-{}", image.name),
        "${{ runner.temp }}/pinned-stage".to_owned(),
    );
    for (name, value) in &mut staged_artifact.with {
        if name == "retention-days" {
            *value = Value::Int(ARTIFACT_RETENTION_DAYS);
        }
    }
    steps.push(staged_artifact);
    RenderedJob {
        id: job_id(image, "pinned-verify"),
        needs: vec![GATE_JOB.to_owned()],
        condition: Some(expression(&format!(
            "{}needs.{GATE_JOB}.outputs.ready == 'true' && ({})",
            after_gate(workflow, &[]),
            events.branch_push()
        ))),
        permissions: permissions(&[
            ("actions", "read"),
            ("contents", "read"),
            ("pull-requests", "read"),
        ]),
        runs_on: workflow.control_runner(),
        timeout_minutes: PUBLISH_TIMEOUT_MINUTES,
        steps,
        ..RenderedJob::default()
    }
}

fn pinned_checkout(image: &ImageConfig, pin: &PinnedImage) -> RenderedStep {
    let mut checkout = sparse_checkout(image);
    if let Some((_, value)) = checkout.with.iter_mut().find(|(name, _)| name == "ref") {
        *value = Value::Text(pin.source_sha.clone());
    }
    checkout
}

fn verify_pinned_binary(image: &ImageConfig, pin: &PinnedImage) -> RenderedStep {
    let binary = image.bins.first().map_or("", String::as_str);
    RenderedStep::command(
        "Verify the staged binary digest".to_owned(),
        format!(
            "velnor-ci image verify --dir {} --sums {}",
            shell_word(&staged(image)),
            shell_word(&format!("{binary}={}", pin.binary_sha256))
        ),
        Trust::Generated,
    )
}

fn pinned_tip_steps() -> [RenderedStep; 2] {
    [
        tip("pinned-tip", None),
        RenderedStep {
            condition: Some(expression("steps.pinned-tip.outputs.ready != 'true'")),
            ..RenderedStep::command(
                "Refuse a superseded publication workflow".to_owned(),
                "false".to_owned(),
                Trust::Generated,
            )
        },
    ]
}

fn pinned_preflights(image: &ImageConfig, pin: &PinnedImage) -> Vec<RenderedStep> {
    let mut steps = Vec::new();
    if let Some(hub) = private_hub(image) {
        let mut step = preflight(&hub);
        if let Some((_, value)) = step.env.iter_mut().find(|(name, _)| name == "IMAGE_TAG") {
            *value = Value::Text(format!("sha-{}", pin.source_sha));
        }
        steps.push(step);
    }
    steps.extend(
        image
            .registries
            .iter()
            .filter(|registry| registry.host == ImageHost::Ghcr)
            .map(ghcr_preflight),
    );
    steps
}

pub(crate) fn pinned_publish_job(
    workflow: &ImageWorkflow<'_>,
    build: &ImageBuild<'_>,
    pin: &PinnedImage,
    events: &Events<'_>,
) -> RenderedJob {
    let image = build.image;
    let mut steps = host_guard();
    steps.extend([
        pinned_checkout(image, pin),
        install_helper(workflow.helper),
        download_to(format!("pinned-{}", image.name), &staged(image)),
    ]);
    steps.extend(pinned_tip_steps());
    steps.push(verify_pinned_binary(image, pin));
    steps.extend(pinned_preflights(image, pin));
    steps.push(restore_modes(image));
    steps.extend(logins(image));
    steps.push(setup_buildx());
    let mut publish = push(image);
    if let Some((_, value)) = publish.with.iter_mut().find(|(name, _)| name == "tags") {
        *value = Value::Text(
            image
                .registries
                .iter()
                .map(|registry| format!("{}:sha-{}", registry.reference(), pin.source_sha))
                .collect::<Vec<_>>()
                .join("\n"),
        );
    }
    if let Some((_, value)) = publish.with.iter_mut().find(|(name, _)| name == "labels") {
        *value = Value::Expr(format!(
            "org.opencontainers.image.source=${{{{ github.server_url }}}}/${{{{ github.repository }}}}\norg.opencontainers.image.revision={}\nio.velnor.compile-checkout={}\nio.velnor.source-tree={}",
            pin.source_sha, pin.checkout_sha, pin.tree_sha
        ));
    }
    steps.push(publish);
    steps.extend(
        image
            .registries
            .iter()
            .map(|registry| pinned_report(registry, pin)),
    );
    RenderedJob {
        id: job_id(image, "pinned-publish"),
        concurrency: Some(RenderedConcurrency {
            group: format!("{}-{}", job_id(image, "pinned-publish"), pin.source_sha),
            cancel_in_progress: false,
            queue: None,
        }),
        outputs: vec![(
            DIGEST_OUTPUT.to_owned(),
            format!("${{{{ steps.{PUSH_STEP}.outputs.digest }}}}"),
        )],
        needs: vec![GATE_JOB.to_owned(), job_id(image, "pinned-verify")],
        condition: Some(expression(&format!(
            "{}needs.{GATE_JOB}.outputs.ready == 'true' && ({})",
            after_gate(workflow, &[job_id(image, "pinned-verify")]),
            events.branch_push()
        ))),
        environment: Some(IMAGE_ENVIRONMENT.to_owned()),
        permissions: registry_scopes(image),
        runs_on: workflow.publish_runner(build),
        timeout_minutes: PUBLISH_TIMEOUT_MINUTES,
        steps,
        ..RenderedJob::default()
    }
}

pub(crate) fn pinned_oci_job(
    workflow: &ImageWorkflow<'_>,
    build: &ImageBuild<'_>,
    pin: &PinnedImage,
    events: &Events<'_>,
) -> RenderedJob {
    let image = build.image;
    let mut steps = host_guard();
    steps.extend([
        pinned_checkout(image, pin),
        install_helper(workflow.helper),
        download_to(format!("pinned-{}", image.name), &staged(image)),
        verify_pinned_binary(image, pin),
        restore_modes(image),
    ]);
    steps.extend(hub_pull_login(image));
    steps.extend([
        setup_buildx(),
        build_oci_step(image, Some(pin)),
        oci_upload(oci_artifact(image, true)),
    ]);
    RenderedJob {
        id: job_id(image, "pinned-oci"),
        concurrency: Some(RenderedConcurrency {
            group: format!("{}-${{{{ github.sha }}}}", job_id(image, "pinned-oci")),
            cancel_in_progress: true,
            queue: None,
        }),
        needs: vec![job_id(image, "pinned-verify")],
        condition: Some(expression(&format!(
            "{}{}",
            after_gate(workflow, &[job_id(image, "pinned-verify")]),
            events.branch_push()
        ))),
        permissions: permissions(&[("contents", "read")]),
        runs_on: workflow.runner.to_string(),
        timeout_minutes: PUBLISH_TIMEOUT_MINUTES,
        steps,
        ..RenderedJob::default()
    }
}

pub(crate) fn pinned_oci_publish_job(
    workflow: &ImageWorkflow<'_>,
    build: &ImageBuild<'_>,
    pin: &PinnedImage,
    events: &Events<'_>,
) -> RenderedJob {
    let image = build.image;
    let mut steps = host_guard();
    steps.extend([
        install_helper(workflow.helper),
        oci_download(oci_artifact(image, true)),
    ]);
    steps.extend(pinned_tip_steps());
    steps.extend(pinned_preflights(image, pin));
    steps.extend([seal_step(image, Some(pin)), push_oci_step(image, Some(pin))]);
    steps.extend(
        image
            .registries
            .iter()
            .map(|registry| pinned_report(registry, pin)),
    );
    RenderedJob {
        id: job_id(image, "pinned-publish"),
        concurrency: Some(RenderedConcurrency {
            group: format!("{}-{}", job_id(image, "pinned-publish"), pin.source_sha),
            cancel_in_progress: false,
            queue: None,
        }),
        outputs: vec![(
            DIGEST_OUTPUT.to_owned(),
            format!("${{{{ steps.{PUSH_STEP}.outputs.digest }}}}"),
        )],
        needs: vec![job_id(image, "pinned-oci"), GATE_JOB.to_owned()],
        condition: Some(expression(&format!(
            "{}needs.{GATE_JOB}.outputs.ready == 'true' && ({})",
            after_gate(workflow, &[job_id(image, "pinned-oci")]),
            events.branch_push()
        ))),
        environment: Some(IMAGE_ENVIRONMENT.to_owned()),
        permissions: registry_scopes(image),
        runs_on: workflow.publish_runner(build),
        timeout_minutes: PUBLISH_TIMEOUT_MINUTES,
        steps,
        ..RenderedJob::default()
    }
}

fn pinned_report(registry: &ImageRegistry, pin: &PinnedImage) -> RenderedStep {
    RenderedStep {
            env: vec![
                ("IMAGE".to_owned(), Value::Text(registry.reference())),
                ("DIGEST".to_owned(), Value::Expr(format!("${{{{ steps.{PUSH_STEP}.outputs.digest }}}}"))),
                ("SOURCE".to_owned(), Value::Text(pin.source_sha.clone())),
                ("CHECKOUT".to_owned(), Value::Text(pin.checkout_sha.clone())),
                ("TREE".to_owned(), Value::Text(pin.tree_sha.clone())),
                ("RUN".to_owned(), Value::Text(pin.image_run.to_string())),
                ("ARTIFACT".to_owned(), Value::Text(pin.artifact_id.to_string())),
            ],
            ..RenderedStep::command(format!("Record the pinned digest pushed to {}", registry.host.name()),
                "printf '%s@%s source=%s compile-checkout=%s tree=%s image-run=%s artifact=%s\\n' \"$IMAGE\" \"$DIGEST\" \"$SOURCE\" \"$CHECKOUT\" \"$TREE\" \"$RUN\" \"$ARTIFACT\" >> \"$GITHUB_STEP_SUMMARY\"".to_owned(),
                Trust::Generated,
            )
        }
}
