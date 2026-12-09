// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};

use crate::facts::TestResult;
use crate::release_token_order::handoff_holds_the_key_and_token_only_in_the_private_sources_job as invariant;

fn mint(id: &str) -> Value {
    json!({"id": id, "run": "velnor-ci app-token --owner=acme", "env": {"KEY": "${{ secrets.APP_KEY }}"}})
}

fn fetch(id: &str) -> Value {
    json!({"run": "velnor-ci fetch --manifest-path Cargo.toml", "env": {"T": format!("${{{{ steps.{id}.outputs.token }}}}")}})
}

fn workflow(producer: Vec<Value>, build: Vec<Value>) -> Value {
    json!({"jobs": {
        "private-sources": {"steps": producer},
        "build-app": {"steps": build},
    }})
}

fn checkout() -> Value {
    json!({"uses": "actions/checkout@v6"})
}

fn clean() -> Value {
    workflow(
        vec![checkout(), mint("private-token"), fetch("private-token")],
        vec![json!({"run": "cargo build"})],
    )
}

fn build_with(run: &str) -> Value {
    workflow(
        vec![checkout(), mint("private-token"), fetch("private-token")],
        vec![json!({"run": run})],
    )
}

fn inside_window(step: Value) -> Value {
    workflow(
        vec![checkout(), mint("private-token"), step, fetch("private-token")],
        vec![json!({"run": "cargo build"})],
    )
}

#[test]
fn release_token_order_accepts_a_clean_handoff_producer() -> TestResult {
    invariant(&clean())
}

#[test]
fn release_token_order_refuses_every_spelling_of_a_secret_in_a_build_job() {
    for run in [
        "echo ${{secrets.APP_KEY}}",
        "echo ${{ toJSON(secrets) }}",
        "echo ${{ secrets['APP_KEY'] }}",
        "echo ${{ secrets.APP_KEY }}",
    ] {
        assert!(invariant(&build_with(run)).is_err(), "{run}");
    }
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
        vec![checkout(), mint("asset-token"), fetch("asset-token"), save.clone(), mint("private-token"), fetch("private-token")],
        vec![json!({"run": "cargo build"})],
    );
    assert!(invariant(&workflow).is_ok());
    let inside = self::workflow(
        vec![checkout(), mint("asset-token"), save, fetch("asset-token"), mint("private-token"), fetch("private-token")],
        vec![json!({"run": "cargo build"})],
    );
    assert!(invariant(&inside).is_err());
}
