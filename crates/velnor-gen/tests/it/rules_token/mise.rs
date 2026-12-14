// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_render::{RenderedJob, RenderedStep, RenderedWorkflow, Rule, Value};

use super::{rules_of, token_job, uses};

fn isolated_mise_with() -> Vec<(String, Value)> {
    vec![
        ("version".to_owned(), Value::Text("2026.11.10".to_owned())),
        (
            "sha256".to_owned(),
            Value::Text(
                "b603a4f48563fc379a794d9ea2cf9f709ed276c9141068604cb0c59fa3e674a9".to_owned(),
            ),
        ),
        ("install".to_owned(), Value::Bool(false)),
        ("cache".to_owned(), Value::Bool(false)),
        ("env".to_owned(), Value::Bool(false)),
        ("export_path".to_owned(), Value::Bool(false)),
        ("add_shims_to_path".to_owned(), Value::Bool(false)),
        (
            "working_directory".to_owned(),
            Value::Expr("${{ runner.temp }}".to_owned()),
        ),
    ]
}

fn isolated_env() -> Vec<(String, Value)> {
    vec![
        ("MISE_NO_CONFIG".to_owned(), Value::Text("1".to_owned())),
        ("MISE_NO_ENV".to_owned(), Value::Text("1".to_owned())),
        ("MISE_NO_HOOKS".to_owned(), Value::Text("1".to_owned())),
        ("MISE_AUTO_INSTALL".to_owned(), Value::Text("0".to_owned())),
    ]
}

fn isolated_token_job(step: RenderedStep, token: RenderedStep) -> RenderedWorkflow {
    RenderedWorkflow {
        jobs: vec![RenderedJob {
            id: "tag".to_owned(),
            runs_on: "ubuntu-26.04".to_owned(),
            timeout_minutes: 10,
            env: isolated_env(),
            steps: vec![step, token],
            ..RenderedJob::default()
        }],
    }
}

pub(super) fn check_isolated_mise_action(action: &str, token: &RenderedStep) {
    let isolated_action = RenderedStep {
        with: isolated_mise_with(),
        ..uses(action)
    };
    assert_eq!(
        rules_of(&isolated_token_job(isolated_action.clone(), token.clone())),
        Vec::<Rule>::new(),
        "{token:?}"
    );
    assert_eq!(
        rules_of(&token_job(
            vec![isolated_action.clone()],
            "ubuntu-26.04",
            token.clone(),
        )),
        [Rule::MiseActionInTokenJob],
        "missing job.env isolation: {token:?}"
    );
    let overriding_step = RenderedStep {
        env: vec![("MISE_NO_CONFIG".to_owned(), Value::Text("0".to_owned()))],
        ..isolated_action
    };
    assert_eq!(
        rules_of(&isolated_token_job(overriding_step, token.clone())),
        [Rule::MiseActionInTokenJob],
        "step env override: {token:?}"
    );
    for extra in [
        ("install_args", Value::Text("gh@2.104.0".to_owned())),
        ("INSTALL_ARGS", Value::Text("gh@2.104.0".to_owned())),
        ("mise_toml", Value::Text("[tools]".to_owned())),
        ("INSTALL", Value::Bool(false)),
        ("SHA256", Value::Text("deadbeef".to_owned())),
    ] {
        let bad = RenderedStep {
            with: [
                isolated_mise_with(),
                vec![(extra.0.to_owned(), extra.1.clone())],
            ]
            .concat(),
            ..uses(action)
        };
        assert_eq!(
            rules_of(&isolated_token_job(bad, token.clone())),
            [Rule::MiseActionInTokenJob],
            "{extra:?} {token:?}"
        );
    }
    let missing_sha = RenderedStep {
        with: isolated_mise_with()
            .into_iter()
            .filter(|(key, _)| key != "sha256")
            .collect(),
        ..uses(action)
    };
    assert_eq!(
        rules_of(&isolated_token_job(missing_sha, token.clone())),
        [Rule::MiseActionInTokenJob],
        "missing sha256: {token:?}"
    );
    let expr_sha = RenderedStep {
        with: isolated_mise_with()
            .into_iter()
            .map(|(k, v)| {
                if k == "sha256" {
                    (k, Value::Expr("${{ env.SHA }}".to_owned()))
                } else {
                    (k, v)
                }
            })
            .collect(),
        ..uses(action)
    };
    assert_eq!(
        rules_of(&isolated_token_job(expr_sha, token.clone())),
        [Rule::MiseActionInTokenJob],
        "arbitrary expr sha256: {token:?}"
    );
}
