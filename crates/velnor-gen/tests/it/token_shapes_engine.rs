// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};

use crate::release_token_pin::{Rendered, token_job_is_pinned_with, token_jobs_are_pinned_with};
use crate::token_shapes::{JOBS_FILE, STEPS_FILE, Shapes, WORKFLOWS_FILE};

type Make = fn() -> Value;

const SCOPE_FIELDS: [(&str, Make); 9] = [
    ("env", || json!({"X": "1"})),
    ("if", || json!("${{ always() }}")),
    ("outputs", || json!({"leak": "${{ steps.app.outputs.token }}"})),
    ("permissions", || json!({"contents": "write"})),
    ("container", || json!({"image": "attacker/image"})),
    ("services", || json!({"db": {"image": "postgres"}})),
    ("secrets", || json!("inherit")),
    ("defaults", || json!({"run": {"shell": "bash"}})),
    ("runs-on", || json!("self-hosted")),
];

const STEP_FIELDS: [(&str, Make); 11] = [
    ("id", || json!("other")),
    ("if", || json!("${{ always() }}")),
    ("uses", || json!("attacker/action@v1")),
    ("with", || json!({"extra": "1"})),
    ("run", || json!("echo changed")),
    ("shell", || json!("bash")),
    ("env", || json!({"PATH": "/tmp/evil"})),
    ("working-directory", || json!("tools")),
    ("continue-on-error", || json!(true)),
    ("continue-on-error", || json!(false)),
    ("timeout-minutes", || json!(1)),
];

pub(crate) fn checkout() -> Value {
    json!({"name": "Check out", "uses": "actions/checkout@abc", "with": {"persist-credentials": false}})
}

pub(crate) fn guard() -> Value {
    json!({"name": "Guard", "run": "velnor-ci release check-config release-plz.toml"})
}

pub(crate) fn guarded() -> Value {
    json!({"name": "Guarded", "run": "release-plz release", "env": {"GITHUB_TOKEN": "${{ steps.app.outputs.token }}"}})
}

pub(crate) fn mint(id: &str) -> Value {
    json!({"name": format!("Mint {id}"), "id": id, "run": "velnor-ci app-token --owner=x", "env": {"K": "${{ secrets.KEY }}"}})
}

pub(crate) fn work(id: &str) -> Value {
    json!({"name": format!("Work {id}"), "run": "velnor-ci release preflight --repo=x", "env": {"T": format!("${{{{ steps.{id}.outputs.token }}}}")}})
}

pub(crate) fn revoke(id: &str) -> Value {
    json!({"name": format!("Revoke {id}"), "if": format!("${{{{ always() && steps.{id}.outputs.token != '' }}}}"), "run": "velnor-ci revoke-token", "continue-on-error": true, "env": {"VELNOR_API_URL": "${{ github.api_url }}", "VELNOR_APP_TOKEN": format!("${{{{ steps.{id}.outputs.token }}}}")}})
}

pub(crate) fn after() -> Value {
    json!({"name": "After", "run": "cargo build"})
}

pub(crate) fn between() -> Value {
    json!({"name": "Between", "run": "cargo check"})
}

pub(crate) fn role_shape(step: &Value, role: &str, token: &str) -> Value {
    json!({"regions": ["window"], "jobs": ["mints"], "step": step, "role": role, "token": token})
}

pub(crate) fn shape(step: &Value, regions: &[&str], label: Option<&str>, requires: &[&str]) -> Value {
    let mut shape = json!({"regions": regions, "jobs": ["mints", "plain"], "step": step});
    if let Some(label) = label {
        shape["label"] = json!(label);
    }
    if !requires.is_empty() {
        shape["requires_before"] = json!(requires);
    }
    shape
}

pub(crate) fn scope() -> Value {
    json!({"runs-on": "ubuntu-26.04", "permissions": {"contents": "read"}})
}

pub(crate) fn plain_scope() -> Value {
    json!({"runs-on": "ubuntu-26.04"})
}

pub(crate) fn step_list() -> Vec<Value> {
    vec![
        shape(&checkout(), &["before"], None, &[]),
        shape(&guard(), &["before"], Some("guard"), &[]),
        role_shape(&mint("app"), "mint", "app"),
        role_shape(&mint("two"), "mint", "two"),
        shape(&work("app"), &["window"], None, &[]),
        shape(&work("two"), &["window"], None, &[]),
        shape(&guarded(), &["window"], None, &["guard"]),
        role_shape(&revoke("app"), "revoke", "app"),
        role_shape(&revoke("two"), "revoke", "two"),
        shape(&between(), &["between"], None, &[]),
        shape(&after(), &["after"], None, &[]),
    ]
}

pub(crate) fn shapes_of(steps: Vec<Value>) -> Shapes {
    Shapes::parse(
        &Value::Array(steps).to_string(),
        &json!([{"name": "mints", "mints": true, "shape": scope()}, {"name": "plain", "mints": false, "shape": plain_scope()}, {"name": "unminting", "mints": false, "shape": scope()}]).to_string(),
        &json!([{"mints": true, "shape": {"defaults": {"run": {"shell": "bash -p {0}"}}}}, {"mints": false, "shape": {"defaults": {"run": {"shell": "bash -p {0}"}}}}, {"mints": false, "shape": {}}]).to_string(),
    )
    .unwrap_or_default()
}

pub(crate) fn shapes() -> Shapes {
    shapes_of(step_list())
}

pub(crate) fn workflow(steps: &[Value]) -> Value {
    json!({
        "defaults": {"run": {"shell": "bash -p {0}"}},
        "jobs": {"job": {"runs-on": "ubuntu-26.04", "permissions": {"contents": "read"}, "steps": steps}},
    })
}

pub(crate) fn check(workflow: &Value) -> Result<(), String> {
    token_job_is_pinned_with(&shapes(), workflow, "job", &workflow["jobs"]["job"])
}

pub(crate) fn clean() -> Vec<Value> {
    vec![checkout(), guard(), mint("app"), work("app"), guarded(), revoke("app"), after()]
}

pub(crate) fn refused_with(outcome: Result<(), String>, needles: &[&str]) {
    assert!(outcome.is_err(), "the guard accepted a changed token job");
    let error = outcome.err().unwrap_or_default();
    for needle in needles {
        assert!(error.contains(needle), "{needle} is missing from: {error}");
    }
}

#[test]
fn a_job_equal_to_the_reviewed_shapes_is_accepted() {
    assert_eq!(check(&workflow(&clean())), Ok(()));
}

#[test]
fn every_step_field_that_differs_from_the_reviewed_value_is_refused_by_name() {
    for at in 0..clean().len() {
        for (field, value) in STEP_FIELDS {
            let mut steps = clean();
            let changed = value();
            if steps[at][field] == changed {
                continue;
            }
            steps[at][field] = changed;
            refused_with(check(&workflow(&steps)), &["matches no reviewed shape", STEPS_FILE]);
        }
    }
}

#[test]
fn a_changed_field_is_named_with_the_step_and_the_new_value() {
    let mut steps = clean();
    steps[3]["run"] = json!("velnor-ci release preflight --repo-url https://attacker.example");
    refused_with(
        check(&workflow(&steps)),
        &["the step Work app", "the field run", "attacker.example", "review the new step shape", STEPS_FILE],
    );
}

#[test]
fn every_job_field_outside_the_reviewed_scope_is_refused_by_name() {
    for (field, value) in SCOPE_FIELDS {
        let mut changed = workflow(&clean());
        changed["jobs"]["job"][field] = value();
        refused_with(check(&changed), &["the job matches no reviewed shape", JOBS_FILE, &format!("the field {field}")]);
    }
}

#[test]
fn a_workflow_env_or_defaults_outside_the_reviewed_shape_is_refused() {
    let mut env = workflow(&clean());
    env["env"] = json!({"GIT_CONFIG_COUNT": "1"});
    refused_with(check(&env), &["the workflow env, defaults and permissions", WORKFLOWS_FILE, "the field env"]);
    let mut shell = workflow(&clean());
    shell["defaults"] = json!({"run": {"shell": "bash"}});
    refused_with(check(&shell), &["the workflow env, defaults and permissions", WORKFLOWS_FILE, "the field defaults"]);
}

#[test]
fn a_job_that_mints_cannot_borrow_a_scope_or_workflow_reviewed_for_plain_jobs() {
    let mut scoped = workflow(&clean());
    scoped["jobs"]["job"] = json!({"runs-on": "ubuntu-26.04", "steps": clean()});
    refused_with(check(&scoped), &["the job matches no reviewed shape", JOBS_FILE]);
    let mut bare = workflow(&clean());
    if let Some(map) = bare.as_object_mut() {
        map.remove("defaults");
    }
    refused_with(check(&bare), &["the workflow env, defaults and permissions match no reviewed shape", WORKFLOWS_FILE]);
}

#[test]
fn a_reviewed_step_in_another_region_is_refused() {
    let mut early = clean();
    early.insert(0, after());
    refused_with(check(&workflow(&early)), &["After", "not for the before region"]);
    let mut late = clean();
    late.push(checkout());
    refused_with(check(&workflow(&late)), &["Check out", "not for the after region"]);
    let mut inside = clean();
    inside.insert(4, between());
    refused_with(check(&workflow(&inside)), &["Between", "not for the window region"]);
}

#[test]
fn a_step_between_two_windows_is_judged_by_its_own_region() {
    let steps = vec![checkout(), mint("app"), work("app"), revoke("app"), between(), mint("two"), work("two"), revoke("two")];
    assert_eq!(check(&workflow(&steps)), Ok(()));
    let mut moved = steps.clone();
    moved[4] = after();
    refused_with(check(&workflow(&moved)), &["After", "not for the between region"]);
}

#[test]
fn a_step_that_needs_a_guard_runs_only_after_the_reviewed_guard() {
    let mut missing = clean();
    missing.remove(1);
    refused_with(check(&workflow(&missing)), &["Guarded", "must precede"]);
}

#[test]
fn a_mint_needs_its_own_reviewed_revoke_step_after_it() {
    let mut steps = clean();
    steps.remove(5);
    refused_with(check(&workflow(&steps)), &["never revoked"]);
    let mut other = clean();
    other[5] = revoke("two");
    refused_with(check(&workflow(&other)), &["revokes a token that no mint of this job created"]);
    let mut early = clean();
    early.swap(2, 5);
    refused_with(check(&workflow(&early)), &["never revoked"]);
    let mut none = clean();
    none.drain(2..6);
    let plain = json!({"jobs": {"job": {"runs-on": "ubuntu-26.04", "steps": none}}});
    refused_with(check(&plain), &["not for the plain region"]);
}

#[test]
fn a_step_that_follows_the_revoke_but_names_the_token_is_not_a_reviewed_step() {
    for spelling in [
        "${{ steps.app.outputs.token }}",
        "${{ steps['app'].outputs.token }}",
        "${{ STEPS.APP.outputs.token }}",
        "${{ toJSON(steps) }}",
    ] {
        let mut steps = clean();
        steps.push(json!({"name": "Late", "run": "cargo build", "env": {"T": spelling}}));
        refused_with(check(&workflow(&steps)), &["the step Late matches no reviewed shape"]);
    }
}

#[test]
fn a_step_reviewed_only_after_the_revoke_is_refused_between_the_mint_and_the_revoke() {
    for at in 3..=5 {
        let mut steps = clean();
        steps.insert(at, after());
        refused_with(check(&workflow(&steps)), &["the step After is reviewed, but not for the window region"]);
    }
}

#[test]
fn a_workflow_without_token_jobs_checks_nothing() {
    let plain = Rendered {
        workflow: json!({"jobs": {"lint": {"runs-on": "x", "steps": [after()]}}}),
    };
    assert_eq!(token_jobs_are_pinned_with(&shapes(), &plain), Ok(0));
}

fn build_job(run: &str) -> Rendered {
    Rendered {
        workflow: json!({
            "defaults": {"run": {"shell": "bash -p {0}"}},
            "jobs": {
                "tag": {"runs-on": "ubuntu-26.04", "permissions": {"contents": "read"}, "steps": clean()},
                "build": {"runs-on": "ubuntu-26.04", "steps": [{"name": "Build", "run": run}]},
            },
        }),
    }
}

#[test]
fn a_job_that_names_the_app_key_or_the_token_is_a_token_job_and_must_mint() {
    for run in [
        "echo ${{secrets.KEY}}",
        "echo ${{ toJSON(secrets) }}",
        "echo ${{ secrets['KEY'] }}",
        "echo ${{ SECRETS.KEY }}",
        "echo ${{ format('}}{0}', secrets.KEY) }}",
        "echo ${{ format('it''s {0}', secrets.KEY) }}",
    ] {
        let outcome = token_jobs_are_pinned_with(&shapes(), &build_job(run));
        assert!(outcome.is_err_and(|error| error.starts_with("build:")), "{run}");
    }
}

#[test]
fn a_job_that_only_looks_like_it_names_a_secret_is_not_a_token_job() {
    for run in [
        "echo ${{ inputs.kind == 'secrets' }} ${{ github.secrets }}",
        "echo ${{ steps.secrets.outputs.value }} ${{ needs.a.outputs.secrets_count }}",
    ] {
        assert_eq!(token_jobs_are_pinned_with(&shapes(), &build_job(run)), Ok(1), "{run}");
    }
}

#[test]
fn a_job_that_inherits_every_secret_is_a_token_job() {
    let mut rendered = build_job("cargo build");
    rendered.workflow["jobs"]["reuse"] = json!({"uses": "./.github/workflows/other.yml", "secrets": "inherit"});
    let outcome = token_jobs_are_pinned_with(&shapes(), &rendered);
    assert!(outcome.is_err_and(|error| error.starts_with("reuse:")));
}

#[test]
fn a_job_that_reads_another_secret_to_mint_a_token_is_refused_as_unreviewed() {
    let mut rendered = build_job("cargo build");
    rendered.workflow["jobs"]["extra"] = json!({
        "runs-on": "ubuntu-26.04",
        "permissions": {"contents": "read"},
        "steps": [
            {"name": "Mint", "id": "x", "run": "velnor-ci token --key ${{ secrets.OTHER_KEY }}"},
            {"name": "Use", "run": "echo hi", "env": {"V": "${{ steps.x.outputs.value }}"}},
        ],
    });
    let outcome = token_jobs_are_pinned_with(&shapes(), &rendered);
    assert!(outcome.clone().is_err_and(|error| error.starts_with("extra:")), "{outcome:?}");
}

#[test]
fn a_step_that_only_names_app_token_does_not_make_a_job_a_token_job() {
    let outcome = token_jobs_are_pinned_with(&shapes(), &build_job("echo app-token"));
    assert_eq!(outcome, Ok(1));
}
