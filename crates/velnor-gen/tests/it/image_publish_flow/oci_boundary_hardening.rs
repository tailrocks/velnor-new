// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_render::{
    RenderedContainer, RenderedJob, RenderedStep, Value, check_oci_image_boundary,
};

use super::oci_boundary::{
    CHECKOUT_SHA, clean_advance_job, clean_oci_job, clean_private_sources_job,
};

fn clean_build_job() -> RenderedJob {
    RenderedJob {
        id: "image-x-build".to_owned(),
        permissions: vec![("contents".to_owned(), "read".to_owned())],
        steps: vec![
            RenderedStep {
                name: "checkout".to_owned(),
                uses: Some(format!("actions/checkout@{CHECKOUT_SHA}")),
                with: vec![("persist-credentials".to_owned(), Value::Bool(false))],
                ..RenderedStep::generated()
            },
            RenderedStep {
                name: "restore".to_owned(),
                uses: Some(
                    "actions/cache/restore@55cc8345863c7cc4c66a329aec7e433d2d1c52a9".to_owned(),
                ),
                with: vec![
                    (
                        "key".to_owned(),
                        Value::Expr("velnor-src-${{ github.sha }}".to_owned()),
                    ),
                    ("restore-keys".to_owned(), Value::Text("velnor-src-".to_owned())),
                ],
                ..RenderedStep::generated()
            },
            RenderedStep {
                name: "tip".to_owned(),
                env: vec![(
                    "GITHUB_TOKEN".to_owned(),
                    Value::Expr("${{ github.token }}".to_owned()),
                )],
                run: Some(
                    ". \"$VELNOR_EXEC\" image gate --repo=\"$REPOSITORY\" --sha=\"$COMMIT\" --only=tip"
                        .to_owned(),
                ),
                ..RenderedStep::generated()
            },
            RenderedStep {
                name: "compile".to_owned(),
                run: Some(". \"$VELNOR_EXEC\" run -- cargo zigbuild --release".to_owned()),
                ..RenderedStep::generated()
            },
        ],
        ..RenderedJob::default()
    }
}

#[test]
fn oci_boundary_hardens_early_checkout_and_expressions() {
    assert_eq!(check_oci_image_boundary(&[clean_build_job()]), Vec::new());

    let mut cases: Vec<(&str, RenderedJob)> = Vec::new();
    for (label, with) in [
        (
            "checkout token",
            vec![(
                "token".to_owned(),
                Value::Expr("${{ github.token }}".to_owned()),
            )],
        ),
        (
            "checkout ssh-key",
            vec![("ssh-key".to_owned(), Value::Text("ssh".to_owned()))],
        ),
        (
            "checkout persist true",
            vec![("persist-credentials".to_owned(), Value::Bool(true))],
        ),
    ] {
        let mut job = clean_build_job();
        job.steps[0].with = with;
        cases.push((label, job));
    }
    for (label, bad) in [
        ("mixed secrets", "${{ SECRETS.FOO }}"),
        ("bracket secrets", "${{ secrets [ 'PAT' ] }}"),
        ("tojson secrets", "${{ toJSON ( secrets ) }}"),
        ("github bracket", "${{ github['token'] }}"),
        ("tojson github", "${{ toJSON(github) }}"),
        ("bare github", "${{ github }}"),
        ("vars expr", "${{ VARS.SECRET_URL }}"),
    ] {
        let mut job = clean_build_job();
        job.steps[1].with[0].1 = Value::Expr(bad.to_owned());
        cases.push((label, job));
    }
    let mut case_login = clean_oci_job();
    case_login.steps.push(RenderedStep {
        uses: Some("Docker/Login-Action@abc".to_owned()),
        ..RenderedStep::generated()
    });
    cases.push(("mixed-case login", case_login));
    let mut app_token = clean_build_job();
    app_token.steps.insert(
        0,
        RenderedStep {
            uses: Some("Actions/Create-GitHub-App-Token@v1".to_owned()),
            ..RenderedStep::generated()
        },
    );
    cases.push(("mixed-case app-token", app_token));
    for (label, job) in cases {
        assert_ne!(check_oci_image_boundary(&[job]), Vec::new(), "{label}");
    }
}

#[test]
fn oci_boundary_hardens_github_token_containers_and_step_fields() {
    let mut cases: Vec<(&str, RenderedJob)> = Vec::new();
    for (label, token) in [
        ("literal ghp", Value::Text("ghp_12345".to_owned())),
        (
            "mint output",
            Value::Expr("${{ steps.mint.outputs.token }}".to_owned()),
        ),
        (
            "bracket secret",
            Value::Expr("${{ secrets['PAT'] }}".to_owned()),
        ),
        (
            "github bracket",
            Value::Expr("${{ github['token'] }}".to_owned()),
        ),
    ] {
        let mut job = clean_build_job();
        job.steps[2].env[0].1 = token;
        cases.push((label, job));
    }
    let mut no_code_env_secret = RenderedJob {
        id: "image-x-publish".to_owned(),
        environment: Some("images".to_owned()),
        env: vec![(
            "PAT".to_owned(),
            Value::Expr("${{ secrets['PAT'] }}".to_owned()),
        )],
        ..RenderedJob::default()
    };
    cases.push(("no-code job env", no_code_env_secret.clone()));
    no_code_env_secret.env.clear();
    no_code_env_secret.container = Some(RenderedContainer {
        image: "${{ secrets.REGISTRY_IMG }}".to_owned(),
        ports: Vec::new(),
        options: None,
        env: Vec::new(),
    });
    cases.push(("container secret", no_code_env_secret.clone()));
    no_code_env_secret.container = None;
    no_code_env_secret.services.push((
        "db".to_owned(),
        RenderedContainer {
            image: "postgres".to_owned(),
            ports: Vec::new(),
            options: None,
            env: vec![(
                "DB_PASSWORD".to_owned(),
                "${{ secrets.DB_PASS }}".to_owned(),
            )],
        },
    ));
    cases.push(("service env secret", no_code_env_secret));
    let mut step_cond = clean_build_job();
    step_cond.steps[0].condition = Some("${{ secrets.FLAG == '1' }}".to_owned());
    cases.push(("step condition", step_cond));
    let mut step_run = clean_build_job();
    step_run.steps[2].run = Some("velnor-ci app-token".to_owned());
    cases.push(("step run app-token", step_run));
    for (label, job) in cases {
        assert_ne!(check_oci_image_boundary(&[job]), Vec::new(), "{label}");
    }
}

#[test]
fn oci_boundary_refuses_raw_repo_scripts_padded_uses_and_images_private_sources() {
    for run in [
        "./script.sh",
        "python3 deploy.py",
        "make release",
        "mise exec -- cargo build",
        ". \"$VELNOR_EXEC\" run -- cargo build",
        "velnor-ci image seal; ./evil.sh",
        "velnor-ci image seal & ./evil.sh",
    ] {
        let mut job = clean_advance_job();
        job.steps.push(RenderedStep {
            run: Some(run.to_owned()),
            ..RenderedStep::generated()
        });
        assert_ne!(check_oci_image_boundary(&[job]), Vec::new(), "{run}");
    }
    let mut local_action = clean_advance_job();
    local_action.steps.push(RenderedStep {
        uses: Some("  ./.github/actions/local  ".to_owned()),
        ..RenderedStep::generated()
    });
    assert_ne!(check_oci_image_boundary(&[local_action]), Vec::new());

    let padded_checkout = RenderedJob {
        id: "image-x-publish".to_owned(),
        environment: Some("images".to_owned()),
        steps: vec![RenderedStep {
            uses: Some(format!("  actions/checkout/ @{CHECKOUT_SHA}  ")),
            ..RenderedStep::generated()
        }],
        ..RenderedJob::default()
    };
    assert_ne!(check_oci_image_boundary(&[padded_checkout]), Vec::new());

    for reserved in ["images", "IMAGES"] {
        let handoff = RenderedJob {
            environment: Some(reserved.to_owned()),
            ..clean_private_sources_job()
        };
        assert_ne!(
            check_oci_image_boundary(&[handoff]),
            Vec::new(),
            "{reserved}"
        );
    }
}
