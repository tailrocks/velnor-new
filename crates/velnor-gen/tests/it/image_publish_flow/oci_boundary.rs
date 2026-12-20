// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::PRIVATE_SOURCES_JOB_NAME;
use velnor_render::{
    RenderedJob, RenderedStep, Value, check_image_boundary, check_oci_image_boundary,
};

use crate::facts::TestResult;
use crate::image_workflow::{image, rendered, sample, uses_of};

pub(super) const CHECKOUT_SHA: &str = "3d3c42e5aac5ba805825da76410c181273ba90b1";
const BUILD_PUSH_SHA: &str = "c3c9e263c25d99ce0380d002d59b67737d91b0dc";
const BUILDX_SHA: &str = "f87e5991a6d7451dcb8d9637bfbc97413f497069";
const LOGIN_SHA: &str = "8aa5831fb8d48d8f76594c7ddde61ae58019f550";

pub(super) fn clean_oci_job() -> RenderedJob {
    RenderedJob {
        id: "image-x-oci".to_owned(),
        permissions: vec![("contents".to_owned(), "read".to_owned())],
        steps: vec![
            RenderedStep {
                name: "checkout".to_owned(),
                uses: Some(format!("actions/checkout@{CHECKOUT_SHA}")),
                ..RenderedStep::generated()
            },
            RenderedStep {
                name: "build".to_owned(),
                uses: Some(format!("docker/build-push-action@{BUILD_PUSH_SHA}")),
                with: vec![("push".to_owned(), Value::Bool(false))],
                ..RenderedStep::generated()
            },
        ],
        ..RenderedJob::default()
    }
}

pub(super) fn clean_advance_job() -> RenderedJob {
    RenderedJob {
        id: "image-x-advance".to_owned(),
        environment: Some("images".to_owned()),
        permissions: vec![
            ("contents".to_owned(), "read".to_owned()),
            ("packages".to_owned(), "write".to_owned()),
        ],
        steps: vec![
            RenderedStep {
                name: "buildx".to_owned(),
                uses: Some(format!("docker/setup-buildx-action@{BUILDX_SHA}")),
                ..RenderedStep::generated()
            },
            RenderedStep {
                name: "login".to_owned(),
                uses: Some(format!("docker/login-action@{LOGIN_SHA}")),
                ..RenderedStep::generated()
            },
            RenderedStep {
                name: "advance".to_owned(),
                run: Some("velnor-ci image advance".to_owned()),
                ..RenderedStep::generated()
            },
        ],
        ..RenderedJob::default()
    }
}

pub(super) fn clean_private_sources_job() -> RenderedJob {
    RenderedJob {
        id: PRIVATE_SOURCES_JOB_NAME.to_owned(),
        environment: Some("private-sources".to_owned()),
        no_deployment: true,
        permissions: vec![("contents".to_owned(), "read".to_owned())],
        steps: vec![RenderedStep {
            name: "checkout".to_owned(),
            uses: Some(format!("actions/checkout@{CHECKOUT_SHA}")),
            ..RenderedStep::generated()
        }],
        ..RenderedJob::default()
    }
}

#[test]
fn oci_boundary_allows_split_jobs_advance_and_private_sources_handoff() {
    let jobs = [
        clean_oci_job(),
        clean_advance_job(),
        clean_private_sources_job(),
    ];
    assert_eq!(check_oci_image_boundary(&jobs), Vec::new());
}

#[test]
fn oci_boundary_refuses_checkout_and_build_push_inside_environment_jobs() {
    let mut env_build_push = clean_oci_job();
    env_build_push.id = "image-x-publish".to_owned();
    env_build_push.environment = Some("images".to_owned());
    assert_ne!(check_oci_image_boundary(&[env_build_push]), Vec::new());

    let env_checkout = RenderedJob {
        id: "image-x-publish".to_owned(),
        environment: Some("images".to_owned()),
        permissions: vec![("contents".to_owned(), "read".to_owned())],
        steps: vec![RenderedStep {
            name: "checkout".to_owned(),
            uses: Some(format!("actions/checkout@{CHECKOUT_SHA}")),
            ..RenderedStep::generated()
        }],
        ..RenderedJob::default()
    };
    assert_ne!(
        check_oci_image_boundary(std::slice::from_ref(&env_checkout)),
        Vec::new()
    );

    let forged_no_deploy = RenderedJob {
        no_deployment: true,
        ..env_checkout
    };
    assert_ne!(check_oci_image_boundary(&[forged_no_deploy]), Vec::new());

    let mut handoff_with_build_push = clean_private_sources_job();
    handoff_with_build_push.steps.push(RenderedStep {
        name: "build".to_owned(),
        uses: Some(format!("Docker/Build-Push-Action/@{BUILD_PUSH_SHA}")),
        ..RenderedStep::generated()
    });
    assert_ne!(
        check_oci_image_boundary(&[handoff_with_build_push]),
        Vec::new()
    );
}

#[test]
fn oci_boundary_treats_build_push_as_code_and_refuses_writes_secrets_and_missing_read() {
    let cases = [
        (
            "packages write",
            RenderedJob {
                permissions: vec![
                    ("contents".to_owned(), "read".to_owned()),
                    ("packages".to_owned(), "write".to_owned()),
                ],
                ..clean_oci_job()
            },
        ),
        (
            "contents write",
            RenderedJob {
                permissions: vec![("contents".to_owned(), "write".to_owned())],
                ..clean_oci_job()
            },
        ),
        (
            "id-token write",
            RenderedJob {
                permissions: vec![
                    ("contents".to_owned(), "read".to_owned()),
                    ("id-token".to_owned(), "write".to_owned()),
                ],
                ..clean_oci_job()
            },
        ),
        (
            "missing contents read",
            RenderedJob {
                permissions: Vec::new(),
                ..clean_oci_job()
            },
        ),
        (
            "job env secret",
            RenderedJob {
                env: vec![(
                    "HUB_TOKEN".to_owned(),
                    Value::Expr("${{ secrets.DOCKERHUB_TOKEN }}".to_owned()),
                )],
                ..clean_oci_job()
            },
        ),
    ];
    for (label, job) in cases {
        assert_ne!(check_oci_image_boundary(&[job]), Vec::new(), "{label}");
    }

    let mut early_token = clean_oci_job();
    early_token.steps.insert(
        0,
        RenderedStep {
            name: "leak".to_owned(),
            env: vec![(
                "GITHUB_TOKEN".to_owned(),
                Value::Expr("${{ github.token }}".to_owned()),
            )],
            ..RenderedStep::generated()
        },
    );
    assert_ne!(check_oci_image_boundary(&[early_token]), Vec::new());

    let mut build_push_with_secret = clean_oci_job();
    build_push_with_secret.steps[1].with.push((
        "secrets".to_owned(),
        Value::Expr("id=tok,env=TOKEN".to_owned()),
    ));
    assert_ne!(
        check_oci_image_boundary(&[build_push_with_secret]),
        Vec::new()
    );

    let mut oci_with_login = clean_oci_job();
    oci_with_login.steps.push(RenderedStep {
        name: "login".to_owned(),
        uses: Some(format!("docker/login-action@{LOGIN_SHA}")),
        ..RenderedStep::generated()
    });
    assert_ne!(check_oci_image_boundary(&[oci_with_login]), Vec::new());
}

#[test]
fn legacy_image_boundary_differs_from_oci_boundary_and_rendered_samples_stay_clean() -> TestResult {
    let legacy_publish = RenderedJob {
        id: "image-x-publish".to_owned(),
        environment: Some("images".to_owned()),
        permissions: vec![
            ("contents".to_owned(), "read".to_owned()),
            ("packages".to_owned(), "write".to_owned()),
        ],
        steps: vec![
            RenderedStep {
                name: "checkout".to_owned(),
                uses: Some(format!("actions/checkout@{CHECKOUT_SHA}")),
                ..RenderedStep::generated()
            },
            RenderedStep {
                name: "build".to_owned(),
                uses: Some(format!("docker/build-push-action@{BUILD_PUSH_SHA}")),
                ..RenderedStep::generated()
            },
        ],
        ..RenderedJob::default()
    };
    assert_eq!(
        check_image_boundary(std::slice::from_ref(&legacy_publish)),
        Vec::new()
    );
    assert_ne!(check_oci_image_boundary(&[legacy_publish]), Vec::new());

    let ci = rendered("image-plain")?;
    assert_eq!(
        uses_of(&ci["jobs"]["image-plain-svc-publish"], "actions/checkout"),
        [] as [&serde_json::Value; 0]
    );
    let sample_repo = sample("image-plain")?;
    assert!(image(&sample_repo).is_ok());
    Ok(())
}
