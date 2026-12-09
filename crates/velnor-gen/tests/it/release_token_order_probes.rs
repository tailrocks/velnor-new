// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};
use velnor_render::PRIVILEGED_SHELL;

use crate::facts::TestResult;
use crate::release_token_order::handoff_holds_the_key_and_token_only_in_the_private_sources_job as invariant;
use crate::release_token_pin::{ENV_REACHES, IN_WINDOW, KEY_WITHOUT_MINT, NAMED_OUTSIDE, NOT_DROPPED, PRODUCER, Rendered, SHELL_NOT_PINNED, Trusted};
use crate::release_token_probes::refuses;

pub(crate) const BUILD: &str = "build-app";

pub(crate) fn mint(id: &str) -> Value {
    json!({
        "id": id,
        "name": "Create a token",
        "run": ". \"$VELNOR_EXEC\" app-token --owner=acme --repository=shared",
        "env": {
            "VELNOR_API_URL": "${{ github.api_url }}",
            "VELNOR_APP_CLIENT_ID": "${{ vars.APP_ID }}",
            "VELNOR_APP_PRIVATE_KEY": "${{ secrets.APP_KEY }}",
        },
    })
}

pub(crate) fn fetch(id: &str) -> Value {
    json!({
        "name": "Fetch the sources",
        "run": ". \"$VELNOR_EXEC\" fetch --manifest-path Cargo.toml",
        "env": {
            "VELNOR_API_URL": "${{ github.api_url }}",
            "VELNOR_PRIVATE_TOKEN": format!("${{{{ steps.{id}.outputs.token }}}}"),
            "VELNOR_SERVER_URL": "${{ github.server_url }}",
        },
    })
}

pub(crate) fn checkout() -> Value {
    json!({"name": "Check out", "uses": "actions/checkout@v6", "with": {"persist-credentials": false}})
}

pub(crate) fn save() -> Value {
    json!({"uses": "actions/cache/save@v5", "with": {"path": "asset"}})
}

pub(crate) fn helper() -> Value {
    json!({"name": "Stage the sources", "run": ". \"$VELNOR_EXEC\" sources stage --job-key a"})
}

pub(crate) fn generated() -> Vec<Value> {
    vec![
        checkout(),
        mint("private-token"),
        fetch("private-token"),
        mint("asset-token"),
        fetch("asset-token"),
        save(),
        helper(),
    ]
}

pub(crate) fn trusting(extra: &[Value]) -> Trusted {
    let steps: Vec<Value> = generated().into_iter().chain(extra.iter().cloned()).collect();
    Trusted::for_jobs(&[PRODUCER, BUILD], &steps, &[])
}

pub(crate) fn workflow(producer: &[Value], build: &[Value]) -> Rendered {
    Rendered {
        workflow: json!({"defaults": {"run": {"shell": PRIVILEGED_SHELL}}, "jobs": {
            PRODUCER: {"steps": producer},
            BUILD: {"steps": build},
        }}),
        trusted: trusting(&[]),
    }
}

pub(crate) fn clean() -> Rendered {
    workflow(
        &[checkout(), mint("private-token"), fetch("private-token")],
        &[json!({"run": "cargo build"})],
    )
}

fn build_with(run: &str) -> Rendered {
    workflow(
        &[checkout(), mint("private-token"), fetch("private-token")],
        &[json!({"run": run})],
    )
}

pub(crate) fn inside_window(step: Value) -> Rendered {
    workflow(
        &[checkout(), mint("private-token"), step, fetch("private-token")],
        &[json!({"run": "cargo build"})],
    )
}

#[test]
fn release_token_order_accepts_a_clean_handoff_producer() -> TestResult {
    invariant(&clean())
}

#[test]
fn release_token_order_refuses_a_secret_named_in_a_build_expression() {
    for run in [
        "echo ${{secrets.APP_KEY}}",
        "echo ${{ toJSON(secrets) }}",
        "echo ${{ secrets['APP_KEY'] }}",
        "echo ${{ SECRETS.APP_KEY }}",
        "echo ${{ Secrets['APP_KEY'] }}",
        "echo ${{ format('}}{0}', secrets.APP_KEY) }}",
        "echo ${{ format('it''s {0}', secrets.APP_KEY) }}",
    ] {
        refuses(invariant(&build_with(run)), KEY_WITHOUT_MINT, "{run}");
    }
}

#[test]
fn release_token_order_refuses_a_secret_in_a_bare_if_of_a_build_job() {
    for condition in ["secrets.APP_KEY != ''", "SECRETS['APP_KEY'] == 'x'"] {
        let step = json!({"if": condition, "run": "cargo build"});
        let workflow = workflow(&[checkout(), mint("private-token"), fetch("private-token")], &[step]);
        refuses(invariant(&workflow), KEY_WITHOUT_MINT, "{condition}");
        let mut job = clean();
        job.workflow["jobs"][BUILD]["if"] = json!(condition);
        refuses(invariant(&job), NAMED_OUTSIDE, "{condition}");
    }
}

#[test]
fn release_token_order_refuses_a_secret_in_the_workflow_env() {
    let mut workflow = clean();
    workflow.workflow["env"] = json!({"K": "${{ secrets.APP_KEY }}"});
    refuses(invariant(&workflow), NAMED_OUTSIDE, "case");
}

#[test]
fn release_token_order_accepts_a_secrets_literal_and_lookalike_properties() {
    let step = json!({"if": "inputs.kind == 'secrets'", "run": "echo ${{ inputs.kind == 'secrets' }} ${{ github.secrets }}"});
    let workflow = workflow(&[checkout(), mint("private-token"), fetch("private-token")], &[step]);
    assert!(invariant(&workflow).is_ok());
}

#[test]
fn release_token_order_accepts_a_step_output_that_only_contains_the_word() {
    let workflow = build_with("echo ${{ steps.secrets.outputs.value }} ${{ needs.a.outputs.secrets_count }}");
    assert!(invariant(&workflow).is_ok());
}

#[test]
fn release_token_order_refuses_a_window_step_that_changes_command_resolution() {
    let cases = [
        json!({"env": {"VELNOR_EXEC": "/tmp/evil"}}),
        json!({"env": {"BASH_ENV": "/tmp/evil"}}),
        json!({"env": {"PATH": "/tmp/evil"}}),
        json!({"shell": "bash"}),
    ];
    for extra in cases {
        let mut step = helper();
        step.as_object_mut().into_iter().for_each(|map| map.extend(extra.as_object().cloned().unwrap_or_default()));
        refuses(invariant(&inside_window(step)), if extra.get("shell").is_some() { SHELL_NOT_PINNED } else { ENV_REACHES }, "{extra}");
    }
    for run in ["velnor-ci sources stage --job-key a <(echo x)", "velnor-ci sources stage --job-key a >(cat)"] {
        refuses(invariant(&inside_window(json!({"run": run}))), IN_WINDOW, "{run}");
    }
    assert!(invariant(&inside_window(helper())).is_ok());
}

#[test]
fn release_token_order_refuses_a_job_key_expression_in_a_window_step() {
    let key = "sources stage --job-key ${{ github.event.pull_request.head.ref }}";
    let step = json!({"run": format!(". \"$VELNOR_EXEC\" {key}")});
    refuses(invariant(&inside_window(step)), IN_WINDOW, "case");
}

#[test]
fn release_token_order_allows_listed_generated_steps_between_two_token_windows_only() {
    let between = |step: Value| {
        workflow(
            &[checkout(), mint("asset-token"), fetch("asset-token"), step, mint("private-token"), fetch("private-token")],
            &[json!({"run": "cargo build"})],
        )
    };
    assert!(invariant(&between(save())).is_ok());
    refuses(invariant(&between(json!({"run": "cargo build"}))), IN_WINDOW, "case");
    refuses(invariant(&between(json!({"uses": "jdx/mise-action@v3"}))), IN_WINDOW, "case");
    let inside = workflow(
        &[checkout(), mint("asset-token"), save(), fetch("asset-token"), mint("private-token"), fetch("private-token")],
        &[json!({"run": "cargo build"})],
    );
    refuses(invariant(&inside), IN_WINDOW, "a cache save inside a window");
}

#[test]
fn release_token_order_finds_the_last_consumer_through_brackets_and_case() {
    for reference in ["${{ steps['private-token'].outputs.token }}", "${{ STEPS.PRIVATE-TOKEN.outputs.token }}", "${{ Steps[ 'Private-Token' ].outputs.token }}"] {
        let late = json!({"run": "cargo build", "env": {"T": reference}});
        let workflow = workflow(
            &[checkout(), mint("private-token"), fetch("private-token"), late],
            &[json!({"run": "cargo build"})],
        );
        refuses(invariant(&workflow), NOT_DROPPED, "{reference}");
    }
}
