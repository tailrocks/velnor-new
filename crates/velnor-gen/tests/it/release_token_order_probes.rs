// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};
use velnor_render::PRIVILEGED_SHELL;

use crate::facts::TestResult;
use crate::release_token_order::handoff_holds_the_key_and_token_only_in_the_private_sources_job as invariant;

pub(crate) fn mint(id: &str) -> Value {
    json!({"id": id, "run": "velnor-ci app-token --owner=acme", "env": {"KEY": "${{ secrets.APP_KEY }}"}})
}

pub(crate) fn fetch(id: &str) -> Value {
    json!({"run": "velnor-ci fetch --manifest-path Cargo.toml", "env": {"T": format!("${{{{ steps.{id}.outputs.token }}}}")}})
}

pub(crate) fn workflow(producer: &[Value], build: &[Value]) -> Value {
    json!({"defaults": {"run": {"shell": PRIVILEGED_SHELL}}, "jobs": {
        "private-sources": {"steps": producer},
        "build-app": {"steps": build},
    }})
}

pub(crate) fn checkout() -> Value {
    json!({"uses": "actions/checkout@v6"})
}

pub(crate) fn clean() -> Value {
    workflow(
        &[checkout(), mint("private-token"), fetch("private-token")],
        &[json!({"run": "cargo build"})],
    )
}

fn build_with(run: &str) -> Value {
    workflow(
        &[checkout(), mint("private-token"), fetch("private-token")],
        &[json!({"run": run})],
    )
}

pub(crate) fn inside_window(step: Value) -> Value {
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
        assert!(invariant(&build_with(run)).is_err(), "{run}");
    }
}

#[test]
fn release_token_order_refuses_a_secret_in_a_bare_if_of_a_build_job() {
    for condition in ["secrets.APP_KEY != ''", "SECRETS['APP_KEY'] == 'x'"] {
        let step = json!({"if": condition, "run": "cargo build"});
        let workflow = workflow(&[checkout(), mint("private-token"), fetch("private-token")], &[step]);
        assert!(invariant(&workflow).is_err(), "{condition}");
        let mut job = clean();
        job["jobs"]["build-app"]["if"] = json!(condition);
        assert!(invariant(&job).is_err(), "{condition}");
    }
}

#[test]
fn release_token_order_refuses_a_secret_in_the_workflow_env() {
    let mut workflow = clean();
    workflow["env"] = json!({"K": "${{ secrets.APP_KEY }}"});
    assert!(invariant(&workflow).is_err());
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
    let helper = |extra: Value| {
        let mut step = json!({"run": ". \"$VELNOR_EXEC\" sources stage --job-key a"});
        step.as_object_mut().into_iter().for_each(|map| map.extend(extra.as_object().cloned().unwrap_or_default()));
        step
    };
    let cases = [
        json!({"env": {"VELNOR_EXEC": "/tmp/evil"}}),
        json!({"env": {"BASH_ENV": "/tmp/evil"}}),
        json!({"env": {"PATH": "/tmp/evil"}}),
        json!({"shell": "bash"}),
    ];
    for extra in cases {
        assert!(invariant(&inside_window(helper(extra.clone()))).is_err(), "{extra}");
    }
    let process = json!({"run": "velnor-ci sources stage --job-key a <(echo x)"});
    assert!(invariant(&inside_window(process)).is_err());
    let process = json!({"run": "velnor-ci sources stage --job-key a >(cat)"});
    assert!(invariant(&inside_window(process)).is_err());
    assert!(invariant(&inside_window(helper(json!({})))).is_ok());
}

#[test]
fn release_token_order_allows_other_steps_between_two_token_windows() {
    let save = json!({"uses": "actions/cache/save@v5", "with": {"path": "asset"}});
    let workflow = workflow(
        &[checkout(), mint("asset-token"), fetch("asset-token"), save.clone(), mint("private-token"), fetch("private-token")],
        &[json!({"run": "cargo build"})],
    );
    assert!(invariant(&workflow).is_ok());
    let inside = self::workflow(
        &[checkout(), mint("asset-token"), save, fetch("asset-token"), mint("private-token"), fetch("private-token")],
        &[json!({"run": "cargo build"})],
    );
    assert!(invariant(&inside).is_err());
}

pub(crate) fn helper() -> Value {
    json!({"run": ". \"$VELNOR_EXEC\" sources stage --job-key a"})
}

#[test]
fn release_token_order_refuses_job_and_workflow_scopes_that_change_command_resolution() {
    let scopes = [
        json!({"env": {"PATH": "/tmp/evil"}}),
        json!({"env": {"BASH_ENV": "/tmp/evil"}}),
        json!({"env": {"path": "/tmp/evil"}}),
        json!({"env": "${{ fromJSON(inputs.env) }}"}),
        json!({"defaults": {"run": {"shell": "bash"}}}),
    ];
    for scope in scopes {
        let mut job = inside_window(helper());
        job["jobs"]["private-sources"].as_object_mut().into_iter().for_each(|map| map.extend(scope.as_object().cloned().unwrap_or_default()));
        assert!(invariant(&job).is_err(), "job {scope}");
        let mut top = inside_window(helper());
        top.as_object_mut().into_iter().for_each(|map| map.extend(scope.as_object().cloned().unwrap_or_default()));
        assert!(invariant(&top).is_err(), "workflow {scope}");
    }
}

#[test]
fn release_token_order_accepts_the_generated_default_shell() {
    let mut workflow = inside_window(helper());
    workflow["defaults"] = json!({"run": {"shell": PRIVILEGED_SHELL}});
    assert!(invariant(&workflow).is_ok());
}

#[test]
fn release_token_order_refuses_a_build_step_between_two_token_windows() {
    let build = |between: Value| {
        workflow(
            &[checkout(), mint("asset-token"), fetch("asset-token"), between, mint("private-token"), fetch("private-token")],
            &[json!({"run": "cargo build"})],
        )
    };
    assert!(invariant(&build(json!({"uses": "actions/cache/save@v5"}))).is_ok());
    assert!(invariant(&build(json!({"run": "cargo build"}))).is_err());
    assert!(invariant(&build(json!({"uses": "jdx/mise-action@v3"}))).is_err());
}

#[test]
fn release_token_order_finds_the_last_consumer_through_brackets_and_case() {
    for reference in ["${{ steps['private-token'].outputs.token }}", "${{ STEPS.PRIVATE-TOKEN.outputs.token }}", "${{ Steps[ 'Private-Token' ].outputs.token }}"] {
        let late = json!({"run": "cargo build", "env": {"T": reference}});
        let workflow = workflow(
            &[checkout(), mint("private-token"), fetch("private-token"), late],
            &[json!({"run": "cargo build"})],
        );
        assert!(invariant(&workflow).is_err(), "{reference}");
    }
}
