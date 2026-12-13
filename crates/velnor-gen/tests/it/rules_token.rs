// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_render::{
    RenderedJob, RenderedMatrix, RenderedMatrixSource, RenderedStep, RenderedWorkflow, Rule, Value,
    check_rules,
};

fn workflow(step: RenderedStep) -> RenderedWorkflow {
    RenderedWorkflow {
        jobs: vec![RenderedJob {
            id: "format".to_owned(),
            runs_on: "ubuntu-26.04".to_owned(),
            timeout_minutes: 10,
            steps: vec![step],
            ..RenderedJob::default()
        }],
    }
}

fn run(text: &str) -> RenderedStep {
    RenderedStep {
        name: "step".to_owned(),
        run: Some(text.to_owned()),
        ..RenderedStep::default()
    }
}

fn uses(text: &str) -> RenderedStep {
    RenderedStep {
        name: "step".to_owned(),
        uses: Some(text.to_owned()),
        ..RenderedStep::default()
    }
}

fn mints() -> [RenderedStep; 2] {
    [
        uses("actions/create-github-app-token@64ab729a6294000f5aa4a4bc0b73d1f32bc45510"),
        RenderedStep {
            id: Some("app".to_owned()),
            ..run(
                "velnor-ci app-token --owner=\"$OWNER\" --repository=\"$REPOSITORY\" --permission=contents:write",
            )
        },
    ]
}

fn token_job(steps: Vec<RenderedStep>, runner: &str, token: RenderedStep) -> RenderedWorkflow {
    RenderedWorkflow {
        jobs: vec![RenderedJob {
            id: "tag".to_owned(),
            runs_on: runner.to_owned(),
            timeout_minutes: 10,
            steps: steps.into_iter().chain([token]).collect(),
            ..RenderedJob::default()
        }],
    }
}

fn rules_of(workflow: &RenderedWorkflow) -> Vec<Rule> {
    check_rules(workflow)
        .err()
        .into_iter()
        .flatten()
        .map(|violation| violation.rule)
        .collect()
}

#[test]
fn a_job_with_the_release_app_token_may_not_use_mise_action_or_run_mise_with_the_repository_config()
{
    let action = "jdx/mise-action@236a21c3b91f5db6d4e174b348674a0f0caac06d";
    assert_eq!(rules_of(&workflow(uses(action))), Vec::<Rule>::new());
    assert_eq!(
        rules_of(&workflow(run("mise exec rust -- cargo test"))),
        Vec::<Rule>::new()
    );
    for token in mints() {
        let job = |steps| token_job(steps, "ubuntu-26.04", token.clone());
        assert_eq!(
            rules_of(&job(vec![uses(action)])),
            [Rule::MiseActionInTokenJob],
            "{token:?}"
        );
        let isolated_action = RenderedStep {
            with: vec![
                ("install".to_owned(), Value::Bool(false)),
                ("cache".to_owned(), Value::Bool(false)),
                ("env".to_owned(), Value::Bool(false)),
                ("export_path".to_owned(), Value::Bool(false)),
                ("add_shims_to_path".to_owned(), Value::Bool(false)),
                (
                    "working_directory".to_owned(),
                    Value::Expr("${{ runner.temp }}".to_owned()),
                ),
            ],
            ..uses(action)
        };
        assert_eq!(
            rules_of(&job(vec![isolated_action.clone()])),
            Vec::<Rule>::new(),
            "{token:?}"
        );
        let with_install_args = RenderedStep {
            with: [
                isolated_action.with,
                vec![("install_args".to_owned(), Value::Text("gh@2.104.0".to_owned()))],
            ]
            .concat(),
            ..uses(action)
        };
        assert_eq!(
            rules_of(&job(vec![with_install_args])),
            [Rule::MiseActionInTokenJob],
            "{token:?}"
        );
        for command in [
            "mise exec aqua:release-plz/release-plz@0.4.3 -- release-plz release",
            "\"$RUNNER_TEMP/mise\" --no-config install aqua:release-plz/release-plz@0.4.3",
            "\"$RUNNER_TEMP/mise\" exec aqua:release-plz/release-plz@0.4.3 -- release-plz release",
        ] {
            assert_eq!(
                rules_of(&job(vec![run(command)])),
                [Rule::MiseReadsRepositoryConfig],
                "{command} {token:?}"
            );
        }
        let isolated = "\"$RUNNER_TEMP/mise\" --no-config --no-env --no-hooks install aqua:release-plz/release-plz@0.4.3";
        assert_eq!(
            rules_of(&job(vec![run(isolated)])),
            Vec::<Rule>::new(),
            "{token:?}"
        );
    }
}

#[test]
fn a_job_with_the_release_app_token_runs_only_on_a_linux_x64_runner() {
    for token in mints() {
        for runner in [
            "ubuntu-26.04",
            "ubuntu-slim",
            "linux-x64-pool",
            "velnor-linux-amd64",
            "ubuntu-26.04-scale-set",
        ] {
            assert_eq!(
                rules_of(&token_job(Vec::new(), runner, token.clone())),
                Vec::<Rule>::new(),
                "{runner} {token:?}"
            );
        }
        for runner in [
            "ubuntu-26.04-arm",
            "macos-15",
            "windows-latest",
            "self-hosted",
            "ubuntu-ampere-pool",
            "ubuntu-x64-arm64-pool",
            "darwin-amd64-notubuntu",
            "ubuntu-26.04-arm-scale-set",
            "ubuntu-26.04-s390x",
            "linux-pool",
        ] {
            assert_eq!(
                rules_of(&token_job(Vec::new(), runner, token.clone())),
                [Rule::TokenJobRunnerNotX64(runner.to_owned())],
                "{runner} {token:?}"
            );
        }
    }
}

#[test]
fn the_legacy_private_token_step_holds_the_app_key_and_is_checked_like_any_other() {
    let step = RenderedStep {
        id: Some("private-token".to_owned()),
        env: vec![(
            "VELNOR_APP_PRIVATE_KEY".to_owned(),
            Value::Expr("${{ secrets.APP_KEY }}".to_owned()),
        )],
        ..run("velnor-ci app-token --owner=acme --repository=sources")
    };
    for (runner, wanted) in [
        ("ubuntu-26.04", Vec::<Rule>::new()),
        (
            "velnor-mac-box",
            vec![Rule::TokenJobRunnerNotX64("velnor-mac-box".to_owned())],
        ),
    ] {
        assert_eq!(
            rules_of(&token_job(Vec::new(), runner, step.clone())),
            wanted,
            "{runner}"
        );
    }
}

fn key_step(name: &str, value: &str) -> RenderedStep {
    RenderedStep {
        env: vec![(name.to_owned(), Value::Expr(value.to_owned()))],
        ..run("echo hold")
    }
}

#[test]
fn the_app_key_is_found_by_its_secret_reference_wherever_it_appears() {
    let reference = "${{ secrets.RELEASE_APP_PRIVATE_KEY }}";
    let steps = [
        key_step("MY_KEY", reference),
        RenderedStep {
            with: vec![("key".to_owned(), Value::Expr(reference.to_owned()))],
            ..uses("actions/checkout@v4")
        },
        run(&format!("echo {reference}")),
    ];
    for step in steps {
        for (runner, wanted) in [
            ("ubuntu-26.04", Vec::<Rule>::new()),
            (
                "velnor-mac-box",
                vec![Rule::TokenJobRunnerNotX64("velnor-mac-box".to_owned())],
            ),
        ] {
            let found: Vec<Rule> = rules_of(&token_job(Vec::new(), runner, step.clone()))
                .into_iter()
                .filter(|rule| matches!(rule, Rule::TokenJobRunnerNotX64(_)))
                .collect();
            assert_eq!(found, wanted, "{runner} {step:?}");
        }
    }
}

#[test]
fn a_step_that_carries_the_app_key_may_not_write_github_env_or_github_output() {
    let reference = "${{ secrets.RELEASE_APP_PRIVATE_KEY }}";
    for target in ["GITHUB_ENV", "GITHUB_OUTPUT"] {
        let relay = RenderedStep {
            run: Some(format!("echo \"k=$MY_KEY\" >> \"${target}\"")),
            ..key_step("MY_KEY", reference)
        };
        let found = rules_of(&token_job(Vec::new(), "ubuntu-26.04", relay));
        assert_eq!(found, [Rule::AppKeyJobWritesEnvironment], "{target}");
    }
}

#[test]
fn a_step_beside_the_app_key_step_may_write_github_output() {
    let reference = "${{ secrets.RELEASE_APP_PRIVATE_KEY }}";
    let found = rules_of(&RenderedWorkflow {
        jobs: vec![RenderedJob {
            id: "release".to_owned(),
            runs_on: "ubuntu-26.04".to_owned(),
            timeout_minutes: 10,
            steps: vec![
                key_step("MY_KEY", reference),
                run("echo \"newest=true\" >> \"$GITHUB_OUTPUT\""),
            ],
            ..RenderedJob::default()
        }],
    });
    assert!(!found.contains(&Rule::AppKeyJobWritesEnvironment), "{found:?}");
}

#[test]
fn a_job_that_holds_the_app_key_or_a_registry_secret_takes_no_matrix() {
    let matrix = RenderedMatrix {
        source: RenderedMatrixSource::Axes {
            axes: vec![(
                "runner".to_owned(),
                vec!["ubuntu-26.04".to_owned(), "velnor-mac-box".to_owned()],
            )],
            include: Vec::new(),
        },
        fail_fast: None,
        max_parallel: None,
    };
    let login = RenderedStep {
        uses: Some("docker/login-action@8aa5831fb8d48d8f76594c7ddde61ae58019f550".to_owned()),
        ..run("login")
    };
    for step in [
        key_step("MY_KEY", "${{ secrets.RELEASE_APP_PRIVATE_KEY }}"),
        run("echo"),
        login,
    ] {
        let found = rules_of(&RenderedWorkflow {
            jobs: vec![RenderedJob {
                id: "legs".to_owned(),
                runs_on: "ubuntu-26.04".to_owned(),
                runs_on_axis: Some("runner".to_owned()),
                self_hosted_legs: vec!["velnor-mac-box".to_owned()],
                matrix: Some(matrix.clone()),
                timeout_minutes: 10,
                steps: vec![step.clone()],
                ..RenderedJob::default()
            }],
        });
        let expected = step.run.as_deref() != Some("echo");
        assert_eq!(found.contains(&Rule::SecretJobMatrix), expected, "{step:?}");
        assert_eq!(
            found.contains(&Rule::TokenJobRunnerNotX64("velnor-mac-box".to_owned())),
            expected,
            "{step:?}"
        );
    }
}

#[test]
fn a_job_that_logs_in_to_a_registry_runs_on_a_linux_x64_runner() {
    let login = RenderedStep {
        uses: Some("docker/login-action@8aa5831fb8d48d8f76594c7ddde61ae58019f550".to_owned()),
        ..run("login")
    };
    for (runner, wanted) in [
        ("ubuntu-26.04-scale-set-publish", Vec::<Rule>::new()),
        (
            "velnor-mac-box",
            vec![Rule::TokenJobRunnerNotX64("velnor-mac-box".to_owned())],
        ),
    ] {
        assert_eq!(
            rules_of(&token_job(Vec::new(), runner, login.clone()))
                .into_iter()
                .filter(|rule| matches!(rule, Rule::TokenJobRunnerNotX64(_)))
                .collect::<Vec<_>>(),
            wanted,
            "{runner}"
        );
    }
}
