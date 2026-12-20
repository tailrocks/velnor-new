// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{ImageConfig, ImageCredential, ImageHost, ImageRegistry, ImageVisibility};

use crate::image::{Events, IMAGE_ENVIRONMENT, ImageBuild, ImageWorkflow};
use crate::image_build::{LIVE_OUTPUT, artifact, checkout, job_id, labels, setup_buildx, staged};
use crate::image_gate::GATE_JOB;
use crate::image_stage::verify_step;
use crate::install_steps::install_helper;
use crate::pinned_actions::{DOCKER_BUILD_PUSH, DOCKER_LOGIN};
use crate::release_binaries::download_to;
use crate::release_steps::{expression, permissions, shell_word, variables};
use crate::rules::{RenderedConcurrency, RenderedJob, RenderedStep, Trust, Value};

pub(crate) const PUBLISH_TIMEOUT_MINUTES: u16 = 30;
const PREFLIGHT_STEP: &str = "preflight";
pub(crate) const PUSH_STEP: &str = "push";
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
    RenderedStep::command(
        "Restore the executable bits of the staged binaries".to_owned(),
        format!("chmod 0755 {}", executables(image)),
        Trust::Generated,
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

pub(crate) struct Hub<'a> {
    registry: &'a ImageRegistry,
    username: &'a ImageCredential,
    token: &'a ImageCredential,
}

pub(crate) fn private_hub(image: &ImageConfig) -> Option<Hub<'_>> {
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

pub(crate) fn ghcr_preflight(registry: &ImageRegistry) -> RenderedStep {
    RenderedStep {
        env: variables(&[("GITHUB_TOKEN", "${{ github.token }}")]),
        ..RenderedStep::command(
            "Refuse to push to a ghcr.io package that is public".to_owned(),
            format!(
                "velnor-ci image ghcr-preflight --repository {}",
                registry.reference()
            ),
            Trust::Generated,
        )
    }
}

pub(crate) fn preflight(hub: &Hub<'_>) -> RenderedStep {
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
        ..RenderedStep::generated()
    }
}

pub(crate) const HUB_PULL_TOKEN_ENV: &str = "VELNOR_HUB_PULL_TOKEN";

pub(crate) fn hub_pull_guard() -> String {
    expression(&format!("env.{HUB_PULL_TOKEN_ENV} != ''"))
}

pub(crate) fn hub_pull_login(image: &ImageConfig) -> Option<RenderedStep> {
    let (username, token) = image.hub_pull.as_ref()?;
    Some(RenderedStep {
        condition: Some(hub_pull_guard()),
        env: vec![(
            HUB_PULL_TOKEN_ENV.to_owned(),
            Value::Expr(token.expression()),
        )],
        with: vec![
            ("username".to_owned(), Value::Expr(username.expression())),
            ("password".to_owned(), Value::Expr(token.expression())),
        ],
        ..DOCKER_LOGIN.step("Log in to docker.io to pull".to_owned(), Trust::Generated)
    })
}

pub(crate) fn logins(image: &ImageConfig) -> Vec<RenderedStep> {
    let pushes_to_hub = image
        .registries
        .iter()
        .any(|registry| registry.host == ImageHost::DockerHub);
    hub_pull_login(image)
        .filter(|_| !pushes_to_hub)
        .into_iter()
        .chain(image.registries.iter().map(login))
        .collect()
}

pub(crate) fn login(registry: &ImageRegistry) -> RenderedStep {
    let name = format!("Log in to {}", registry.host.name());
    let step = DOCKER_LOGIN.step(name, Trust::Generated);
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

pub(crate) fn push(image: &ImageConfig) -> RenderedStep {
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
        ..DOCKER_BUILD_PUSH.step(
            format!("Build and push the {} image", image.name),
            Trust::Configured,
        )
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
        ..RenderedStep::command(
            "Check that the commit is still the tip of the default branch".to_owned(),
            "velnor-ci image gate --repo=\"$REPOSITORY\" --sha=\"$COMMIT\" --only=tip".to_owned(),
            Trust::Generated,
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
            ..RenderedStep::command(
                format!("Say why: {name}"),
                format!("echo \"::error title=Image::{message}\""),
                Trust::Generated,
            )
        },
        RenderedStep {
            condition: Some(condition),
            ..RenderedStep::command(name.to_owned(), "false".to_owned(), Trust::Generated)
        },
    ]
}

pub(crate) fn report(registry: &ImageRegistry) -> Vec<RenderedStep> {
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
        ..RenderedStep::command(
            format!("Record the digest pushed to {host}"),
            "echo \"$IMAGE $DIGEST\" >> \"$GITHUB_STEP_SUMMARY\"".to_owned(),
            Trust::Generated,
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
    steps.extend(logins(image));
    steps.push(setup_buildx());
    steps.push(push(image));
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
