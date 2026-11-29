// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{
    ImageConfig, ImageCredential, ImageHost, ImageRegistry, ImageVisibility, PinnedImage,
};

use crate::image::{Events, IMAGE_ENVIRONMENT, ImageBuild, ImageWorkflow};
use crate::image_build::{LIVE_OUTPUT, artifact, checkout, job_id, labels, setup_buildx, staged};
use crate::image_gate::GATE_JOB;
use crate::image_stage::verify_step;
use crate::install_steps::install_helper;
use crate::pinned_actions::{DOCKER_BUILD_PUSH, DOCKER_LOGIN};
use crate::release_binaries::{command, download_to, upload};
use crate::release_steps::{expression, permissions, shell_word, variables};
use crate::rules::{RenderedConcurrency, RenderedJob, RenderedStep, Value};

const PUBLISH_TIMEOUT_MINUTES: u16 = 30;
const PREFLIGHT_STEP: &str = "preflight";
const PUSH_STEP: &str = "push";
pub(crate) const TIP_STEP: &str = "tip";
pub(crate) const DIGEST_OUTPUT: &str = "digest";

pub(crate) fn registry_scopes(image: &ImageConfig) -> Vec<(String, String)> {
    let mut scopes = vec![("contents", "read")];
    if image
        .registries
        .iter()
        .any(|registry| registry.host == ImageHost::Ghcr)
    {
        scopes.push(("packages", "write"));
    }
    permissions(&scopes)
}

pub(crate) fn sparse_checkout(image: &ImageConfig) -> RenderedStep {
    let mut paths = vec![format!("/{}", image.dockerfile)];
    paths.push(format!("/{}.dockerignore", image.dockerfile));
    paths.push(if image.context == "." {
        "/.dockerignore".to_owned()
    } else {
        format!("/{}/.dockerignore", image.context)
    });
    paths.extend(image.inputs.iter().map(|input| format!("/{input}")));
    let mut step = checkout();
    "Check out the Dockerfile and its inputs".clone_into(&mut step.name);
    step.with.splice(
        0..0,
        [
            (
                "ref".to_owned(),
                Value::Expr("${{ github.sha }}".to_owned()),
            ),
            ("sparse-checkout".to_owned(), Value::Text(paths.join("\n"))),
            ("sparse-checkout-cone-mode".to_owned(), Value::Bool(false)),
        ],
    );
    step
}

pub(crate) fn restore_modes(image: &ImageConfig) -> RenderedStep {
    command(
        "Restore the executable bits of the staged binaries".to_owned(),
        format!("chmod 0755 {}", executables(image)),
    )
}

fn executables(image: &ImageConfig) -> String {
    image
        .bins
        .iter()
        .map(|bin| shell_word(&format!("{}/{bin}", staged(image))))
        .collect::<Vec<_>>()
        .join(" ")
}

struct Hub<'a> {
    registry: &'a ImageRegistry,
    username: &'a ImageCredential,
    token: &'a ImageCredential,
}

fn private_hub(image: &ImageConfig) -> Option<Hub<'_>> {
    image.registries.iter().find_map(|registry| {
        let private = registry.host == ImageHost::DockerHub
            && registry.visibility == ImageVisibility::Private;
        match (&registry.username, &registry.token) {
            (Some(username), Some(token)) if private => Some(Hub {
                registry,
                username,
                token,
            }),
            _ => None,
        }
    })
}

fn ghcr_preflight(registry: &ImageRegistry) -> RenderedStep {
    RenderedStep {
        env: variables(&[("GITHUB_TOKEN", "${{ github.token }}")]),
        ..command(
            "Refuse to push to a ghcr.io package that is public".to_owned(),
            format!(
                "velnor-ci image ghcr-preflight --repository {}",
                registry.reference()
            ),
        )
    }
}

fn preflight(hub: &Hub<'_>) -> RenderedStep {
    let Hub {
        registry,
        username,
        token,
    } = hub;
    RenderedStep {
        id: Some(PREFLIGHT_STEP.to_owned()),
        name: "Refuse to push to a Docker Hub repository that is missing or public".to_owned(),
        env: vec![
            (
                "VELNOR_HUB_USERNAME".to_owned(),
                Value::Expr(username.expression()),
            ),
            (
                "VELNOR_HUB_TOKEN".to_owned(),
                Value::Expr(token.expression()),
            ),
            (
                "IMAGE_TAG".to_owned(),
                Value::Expr("sha-${{ github.sha }}".to_owned()),
            ),
        ],
        run: Some(format!(
            "velnor-ci image preflight --repository {} --tag \"$IMAGE_TAG\"",
            registry.repository
        )),
        ..RenderedStep::default()
    }
}

pub(crate) fn login(registry: &ImageRegistry) -> RenderedStep {
    let name = format!("Log in to {}", registry.host.name());
    let step = DOCKER_LOGIN.step(name);
    let with = match (&registry.username, &registry.token) {
        (Some(username), Some(token)) => vec![
            ("username".to_owned(), Value::Expr(username.expression())),
            ("password".to_owned(), Value::Expr(token.expression())),
        ],
        _ => vec![
            ("registry".to_owned(), Value::Text("ghcr.io".to_owned())),
            (
                "username".to_owned(),
                Value::Expr("${{ github.actor }}".to_owned()),
            ),
            (
                "password".to_owned(),
                Value::Expr("${{ github.token }}".to_owned()),
            ),
        ],
    };
    RenderedStep { with, ..step }
}

fn tags(image: &ImageConfig) -> Value {
    let lines: Vec<String> = image
        .registries
        .iter()
        .map(|registry| format!("{}:sha-${{{{ github.sha }}}}", registry.reference()))
        .collect();
    Value::Expr(lines.join("\n"))
}

fn push(image: &ImageConfig) -> RenderedStep {
    let attested = image.attestations;
    let attestation = |on: &str| {
        if attested {
            Value::Text(on.to_owned())
        } else {
            Value::Bool(false)
        }
    };
    RenderedStep {
        id: Some(PUSH_STEP.to_owned()),
        with: vec![
            ("context".to_owned(), Value::Text(image.context.clone())),
            ("file".to_owned(), Value::Text(image.dockerfile.clone())),
            (
                "platforms".to_owned(),
                Value::Text("linux/amd64".to_owned()),
            ),
            ("push".to_owned(), Value::Bool(true)),
            ("provenance".to_owned(), attestation("mode=max")),
            ("sbom".to_owned(), Value::Bool(attested)),
            ("tags".to_owned(), tags(image)),
            ("labels".to_owned(), labels()),
        ],
        ..DOCKER_BUILD_PUSH.step(format!("Build and push the {} image", image.name))
    }
}

pub(crate) fn tip(id: &str, condition: Option<String>) -> RenderedStep {
    RenderedStep {
        id: Some(id.to_owned()),
        condition,
        env: variables(&[
            ("GITHUB_TOKEN", "${{ github.token }}"),
            ("REPOSITORY", "${{ github.repository }}"),
            ("COMMIT", "${{ github.sha }}"),
        ]),
        ..command(
            "Check that the commit is still the tip of the default branch".to_owned(),
            "velnor-ci image gate --repo=\"$REPOSITORY\" --sha=\"$COMMIT\" --only=tip".to_owned(),
        )
    }
}

pub(crate) fn host_guard() -> Vec<RenderedStep> {
    guard(
        "github.server_url != 'https://github.com'",
        "Image workflows run on github.com only: their artifact actions and ghcr.io do not work on a GitHub Enterprise Server or a custom domain",
        "Refuse a GitHub host other than github.com",
    )
}

pub(crate) fn private_source_guard() -> Vec<RenderedStep> {
    guard(
        "github.event.repository.visibility != 'private'",
        "The staged binaries contain private dependencies and the artifact of a public or internal repository is downloadable by every signed-in user or enterprise member who can read it, so image builds with private_sources need a private repository",
        "Refuse to stage private-source binaries in a public repository",
    )
}

fn guard(when: &str, message: &str, name: &str) -> Vec<RenderedStep> {
    let condition = expression(when);
    vec![
        RenderedStep {
            condition: Some(condition.clone()),
            ..command(
                format!("Say why: {name}"),
                format!("echo \"::error title=Image::{message}\""),
            )
        },
        RenderedStep {
            condition: Some(condition),
            ..command(name.to_owned(), "false".to_owned())
        },
    ]
}

fn report(registry: &ImageRegistry) -> Vec<RenderedStep> {
    let reference = format!("{}:sha-${{{{ github.sha }}}}", registry.reference());
    let host = registry.host.name();
    vec![RenderedStep {
        env: vec![
            ("IMAGE".to_owned(), Value::Expr(reference)),
            (
                "DIGEST".to_owned(),
                Value::Expr(format!("${{{{ steps.{PUSH_STEP}.outputs.digest }}}}")),
            ),
        ],
        ..command(
            format!("Record the digest pushed to {host}"),
            "echo \"$IMAGE $DIGEST\" >> \"$GITHUB_STEP_SUMMARY\"".to_owned(),
        )
    }]
}

pub(crate) fn publish_job(
    workflow: &ImageWorkflow<'_>,
    build: &ImageBuild<'_>,
    compile: &str,
    events: &Events<'_>,
) -> RenderedJob {
    let image = build.image;
    let hub = private_hub(image);
    let mut steps = host_guard();
    steps.extend([
        sparse_checkout(image),
        install_helper(workflow.helper),
        download_to(artifact(image), &staged(image)),
        verify_step(compile, image),
    ]);
    steps.extend(hub.as_ref().map(preflight));
    steps.extend(
        image
            .registries
            .iter()
            .filter(|registry| registry.host == ImageHost::Ghcr)
            .map(ghcr_preflight),
    );
    steps.push(restore_modes(image));
    steps.push(setup_buildx());
    steps.extend(image.registries.iter().map(login));
    steps.push(push(image));
    for registry in &image.registries {
        steps.extend(report(registry));
    }
    RenderedJob {
        concurrency: Some(RenderedConcurrency {
            group: format!("{}-${{{{ github.sha }}}}", job_id(image, "publish")),
            cancel_in_progress: false,
        }),
        id: job_id(image, "publish"),
        outputs: vec![(
            DIGEST_OUTPUT.to_owned(),
            format!("${{{{ steps.{PUSH_STEP}.outputs.digest }}}}"),
        )],
        needs: vec![compile.to_owned(), GATE_JOB.to_owned()],
        condition: Some(expression(&format!(
            "needs.{GATE_JOB}.outputs.ready == 'true' && needs.{compile}.outputs.{LIVE_OUTPUT} == 'true' && {}{}",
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
            ..command(
                "Refuse a superseded publication workflow".to_owned(),
                "false".to_owned(),
            )
        },
    ]);
    steps.push(RenderedStep {
        env: variables(&[("GITHUB_TOKEN", "${{ github.token }}"), ("REPOSITORY", "${{ github.repository }}")]),
        ..command(
            "Verify the pinned reviewed artifact".to_owned(),
            format!("velnor-ci image verify-pinned --repo=\"$REPOSITORY\" --source-sha={} --checkout-sha={} --tree-sha={} --pull-request={} --image-run-id={} --ci-run-id={} --artifact-id={} --artifact-name={} --archive-sha256={} --binary={} --binary-sha256={} --image-workflow=.github/workflows/image.yml --ci-workflow=.github/workflows/ci.yml --image-attempt=1 --ci-attempt=1 --image-build-job={} --image-check-job={} --required-job={} --out=\"$RUNNER_TEMP/pinned-stage\"",
                pin.source_sha, pin.checkout_sha, pin.tree_sha, pin.pull_request, pin.image_run, pin.ci_run, pin.artifact_id,
                shell_word(&artifact(image)), pin.artifact_sha256, shell_word(binary), pin.binary_sha256,
                shell_word(compile), shell_word(&job_id(image, "check")), shell_word(workflow.required_check))
        )
    });
    steps.push(upload(
        format!("pinned-{}", image.name),
        "${{ runner.temp }}/pinned-stage".to_owned(),
    ));
    RenderedJob {
        id: job_id(image, "pinned-verify"),
        needs: vec![GATE_JOB.to_owned()],
        condition: Some(expression(&format!(
            "needs.{GATE_JOB}.outputs.ready == 'true' && ({})",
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

pub(crate) fn pinned_publish_job(
    workflow: &ImageWorkflow<'_>,
    build: &ImageBuild<'_>,
    pin: &PinnedImage,
    events: &Events<'_>,
) -> RenderedJob {
    let image = build.image;
    let binary = image.bins.first().map_or("", String::as_str);
    let mut checkout = sparse_checkout(image);
    if let Some((_, value)) = checkout.with.iter_mut().find(|(name, _)| name == "ref") {
        *value = Value::Text(pin.source_sha.clone());
    }
    let mut steps = host_guard();
    steps.extend([
        checkout,
        install_helper(workflow.helper),
        download_to(format!("pinned-{}", image.name), &staged(image)),
    ]);
    steps.push(tip("pinned-tip", None));
    steps.push(RenderedStep {
        condition: Some(expression("steps.pinned-tip.outputs.ready != 'true'")),
        ..command(
            "Refuse a superseded publication workflow".to_owned(),
            "false".to_owned(),
        )
    });
    steps.push(command(
        "Verify the staged binary digest".to_owned(),
        format!(
            "velnor-ci image verify --dir {} --sums {}",
            shell_word(&staged(image)),
            shell_word(&format!("{binary}={}", pin.binary_sha256))
        ),
    ));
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
    steps.push(restore_modes(image));
    steps.push(setup_buildx());
    steps.extend(image.registries.iter().map(login));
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
        }),
        outputs: vec![(
            DIGEST_OUTPUT.to_owned(),
            format!("${{{{ steps.{PUSH_STEP}.outputs.digest }}}}"),
        )],
        needs: vec![GATE_JOB.to_owned(), job_id(image, "pinned-verify")],
        condition: Some(expression(&format!(
            "needs.{GATE_JOB}.outputs.ready == 'true' && ({})",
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
            ..command(format!("Record the pinned digest pushed to {}", registry.host.name()),
                "printf '%s@%s source=%s compile-checkout=%s tree=%s image-run=%s artifact=%s\\n' \"$IMAGE\" \"$DIGEST\" \"$SOURCE\" \"$CHECKOUT\" \"$TREE\" \"$RUN\" \"$ARTIFACT\" | tee -a \"$GITHUB_STEP_SUMMARY\"".to_owned())
        }
}
