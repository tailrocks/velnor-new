// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_render::{RenderedJob, RenderedStep, RenderedWorkflow, Rule, Value, check_rules};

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

#[test]
fn a_token_job_with_a_matrix_runner_is_judged_on_every_leg() {
    let token = mints().into_iter().next().unwrap_or_default();
    let job = |axis: Option<&str>, legs: &[(&str, bool)]| {
        let mut workflow = token_job(Vec::new(), "ubuntu-26.04", token.clone());
        workflow.jobs[0].runs_on_axis = axis.map(str::to_owned);
        workflow.jobs[0].self_hosted_legs = legs
            .iter()
            .filter(|(_, hosted)| !hosted)
            .map(|(label, _)| (*label).to_owned())
            .collect();
        workflow
    };
    let refused = |label: &str| vec![Rule::TokenJobRunnerNotX64(label.to_owned())];
    assert_eq!(
        rules_of(&job(Some("runner"), &[("ubuntu-26.04", true), ("ubuntu-26.04-scale-set", false)])),
        Vec::<Rule>::new()
    );
    assert_eq!(
        rules_of(&job(Some("runner"), &[("ubuntu-26.04-scale-set", false), ("velnor-arm", false)])),
        refused("velnor-arm")
    );
    assert_eq!(
        rules_of(&job(Some("runner"), &[("ubuntu-26.04", true), ("ubuntu-26.04-arm", true)])),
        refused("ubuntu-26.04-arm")
    );
    assert_eq!(
        rules_of(&job(Some("runner"), &[("velnor-arm", false), ("macos-15", true)])),
        [refused("velnor-arm"), refused("macos-15")].concat()
    );
    assert_eq!(
        rules_of(&job(Some("runner"), &[])),
        refused("${{ matrix.runner }}")
    );
}
