// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};

use crate::release_token_pin::{Rendered, token_job_is_pinned_with, token_jobs_are_pinned_with};
use crate::token_shapes::Shapes;
use crate::token_shapes_engine::{
    after, checkout, clean, guard, guarded, mint, plain_scope, refused_with, revoke, role_shape, scope,
    shape, step_list, work, workflow,
};
use crate::token_shapes_record::{observe, recorded};

fn parse(steps: Vec<Value>, jobs: &Value) -> Shapes {
    Shapes::parse(
        &Value::Array(steps).to_string(),
        &jobs.to_string(),
        &json!([{"mints": true, "shape": {"defaults": {"run": {"shell": "bash -p {0}"}}}}, {"mints": false, "shape": {}}]).to_string(),
    )
    .unwrap_or_default()
}

fn both_scopes() -> Value {
    json!([{"name": "mints", "mints": true, "shape": scope()}, {"name": "plain", "mints": false, "shape": plain_scope()}])
}

fn gated_revoke(id: &str, condition: &str) -> Value {
    json!({"name": format!("Revoke {id}"), "if": format!("${{{{ {condition} && steps.{id}.outputs.token != '' }}}}"), "run": "velnor-ci revoke-token"})
}

fn check_with(shapes: &Shapes, steps: &[Value]) -> Result<(), String> {
    let workflow = workflow(steps);
    token_job_is_pinned_with(shapes, &workflow, "job", &workflow["jobs"]["job"])
}

fn pool_with(extra: Vec<Value>) -> Shapes {
    let mut steps = step_list();
    steps.extend(extra);
    parse(steps, &both_scopes())
}

#[test]
fn a_revoke_that_is_not_exactly_the_token_present_form_does_not_close_the_window() {
    let tip = gated_revoke("app", "steps.tip.outputs.ready == 'true'");
    let cached = gated_revoke("app", "steps.cache.outputs.cache-hit != 'true'");
    let shapes = pool_with(vec![role_shape(&tip, "revoke", "app"), role_shape(&cached, "revoke", "app")]);
    for gated in [&tip, &cached] {
        let mut steps = clean();
        steps[5] = gated.clone();
        refused_with(check_with(&shapes, &steps), &["the token app is never revoked", "always() && steps.app.outputs.token != ''"]);
    }
    let mut two = clean();
    two[5] = tip.clone();
    two.insert(6, cached.clone());
    refused_with(check_with(&shapes, &two), &["the token app is never revoked"]);
    assert_eq!(check_with(&shapes, &clean()), Ok(()));
}

#[test]
fn an_unconditional_mint_with_a_cache_gated_revoke_is_refused() {
    let cached = gated_revoke("app", "steps.cache.outputs.cache-hit != 'true'");
    let shapes = pool_with(vec![role_shape(&cached, "revoke", "app")]);
    let mut steps = clean();
    steps[5] = cached;
    refused_with(check_with(&shapes, &steps), &["never revoked"]);
}

fn login() -> Value {
    json!({"name": "Log in to Docker Hub", "uses": "docker/login-action@abc", "with": {"password": "${{ secrets.DOCKERHUB_TOKEN }}"}})
}

fn publish_scope() -> Value {
    json!({"runs-on": "ubuntu-26.04", "if": "${{ github.event_name == 'push' }}"})
}

fn pull_request_scope() -> Value {
    json!({"runs-on": "ubuntu-26.04", "if": "${{ github.event_name == 'pull_request' || github.event_name == 'push' }}"})
}

fn scoped(step: &Value, job: &str) -> Value {
    let mut value = shape(step, &["plain"], None, &[]);
    value["jobs"] = json!([job]);
    value
}

fn registry_shapes() -> Shapes {
    parse(
        vec![scoped(&login(), "publish"), scoped(&after(), "publish"), scoped(&after(), "pull-request")],
        &json!([
            {"name": "publish", "mints": false, "shape": publish_scope()},
            {"name": "pull-request", "mints": false, "shape": pull_request_scope()},
        ]),
    )
}

fn registry_job(scope: Value, steps: &[Value]) -> Value {
    let mut job = scope;
    job["steps"] = json!(steps);
    json!({"jobs": {"job": job}})
}

#[test]
fn a_step_reviewed_in_one_job_scope_is_refused_in_another_scope() {
    let shapes = registry_shapes();
    let published = registry_job(publish_scope(), &[login(), after()]);
    assert_eq!(token_job_is_pinned_with(&shapes, &published, "job", &published["jobs"]["job"]), Ok(()));
    let leaked = registry_job(pull_request_scope(), &[login(), after()]);
    refused_with(
        token_job_is_pinned_with(&shapes, &leaked, "job", &leaked["jobs"]["job"]),
        &["Log in to Docker Hub", "not in the scope of this job"],
    );
    let own = registry_job(pull_request_scope(), &[after()]);
    assert_eq!(token_job_is_pinned_with(&shapes, &own, "job", &own["jobs"]["job"]), Ok(()));
}

#[test]
fn a_scope_reviewed_for_jobs_that_mint_does_not_admit_a_job_that_does_not() {
    let shapes = parse(vec![scoped(&after(), "mints")], &json!([{"name": "mints", "mints": true, "shape": scope()}]));
    let plain = registry_job(scope(), &[after()]);
    refused_with(
        token_job_is_pinned_with(&shapes, &plain, "job", &plain["jobs"]["job"]),
        &["the job matches no reviewed shape"],
    );
}

#[test]
fn a_second_checkout_between_the_guard_and_the_guarded_step_is_refused() {
    let steps = vec![checkout(), guard(), checkout(), mint("app"), work("app"), guarded(), revoke("app"), after()];
    refused_with(check_with(&crate::token_shapes_engine::shapes(), &steps), &["Guarded", "must precede"]);
    let mut other_condition = vec![checkout(), guard(), mint("app"), work("app"), guarded(), revoke("app"), after()];
    other_condition[1]["if"] = json!("${{ steps.newest.outputs.newest == 'true' }}");
    let mut shapes = step_list();
    shapes.push(shape(&other_condition[1], &["before"], Some("guard"), &[]));
    refused_with(check_with(&parse(shapes, &both_scopes()), &other_condition), &["Guarded", "must precede"]);
}

fn export() -> Value {
    json!({"name": "Export", "uses": "actions/github-script@abc", "with": {"script": "core.exportVariable('ACTIONS_RUNTIME_TOKEN', process.env.ACTIONS_RUNTIME_TOKEN);"}})
}

fn seal() -> Value {
    json!({"name": "Seal", "run": "velnor-ci sources seal"})
}

#[test]
fn nothing_but_the_reviewed_steps_runs_after_the_runtime_token_is_exported() {
    let mut steps = step_list();
    steps.push(shape(&export(), &["exported"], None, &[]));
    steps.push(shape(&seal(), &["exported"], None, &[]));
    let shapes = parse(steps, &both_scopes());
    let sealed = vec![checkout(), guard(), mint("app"), work("app"), guarded(), revoke("app"), export(), seal()];
    assert_eq!(check_with(&shapes, &sealed), Ok(()));
    let mut appended = sealed.clone();
    appended.push(after());
    refused_with(check_with(&shapes, &appended), &["After", "not for the exported region"]);
    let mut before_the_seal = sealed;
    before_the_seal.insert(7, after());
    refused_with(check_with(&shapes, &before_the_seal), &["After", "not for the exported region"]);
}

#[test]
fn one_revoke_does_not_cover_two_mints_of_the_same_token() {
    let steps = vec![checkout(), guard(), mint("app"), mint("app"), work("app"), guarded(), revoke("app"), after()];
    refused_with(check_with(&crate::token_shapes_engine::shapes(), &steps), &["the token app is minted twice"]);
}

fn rendered_with(job: &Value) -> Rendered {
    Rendered {
        workflow: json!({"defaults": {"run": {"shell": "bash -p {0}"}}, "jobs": {"extra": job}}),
    }
}

#[test]
fn a_mint_is_a_token_job_whatever_its_key_source() {
    let shapes = crate::token_shapes_engine::shapes();
    for (step, label) in [
        (json!({"name": "Mint", "id": "x", "run": "velnor-ci app-token --owner=acme", "env": {"K": "${{ vars.APP_KEY }}"}}), "a variable key"),
        (json!({"name": "Mint", "id": "x", "run": ". \"$VELNOR_EXEC\" app-token --owner=acme", "env": {"K": "${{ inputs.key }}"}}), "an input key"),
        (json!({"name": "Mint", "id": "x", "uses": "actions/create-github-app-token@abc", "with": {"private-key": "${{ vars.K }}"}}), "the action"),
    ] {
        let rendered = rendered_with(&json!({"runs-on": "ubuntu-26.04", "permissions": {"contents": "read"}, "steps": [step]}));
        let outcome = token_jobs_are_pinned_with(&shapes, &rendered);
        assert!(outcome.clone().is_err_and(|error| error.starts_with("extra:")), "{label}: {outcome:?}");
    }
}

#[test]
fn the_recorder_refuses_a_new_mint_until_it_has_a_role() {
    let shapes = crate::token_shapes_engine::shapes();
    let fresh = json!({"name": "Mint again", "id": "again", "run": "velnor-ci app-token --owner=acme", "env": {"K": "${{ secrets.OTHER_KEY }}"}});
    let rendered = rendered_with(&json!({"runs-on": "ubuntu-26.04", "permissions": {"contents": "read"}, "steps": [fresh, revoke("again")]}));
    let outcome = observe(&shapes, &[(String::from("fresh"), rendered)]).and_then(|seen| recorded(&seen));
    assert!(outcome.clone().is_err_and(|error| error.contains("mints a token")), "{outcome:?}");
}

#[test]
fn a_string_needs_names_the_producer() {
    for needs in [json!("private-sources"), json!(["gate", "private-sources"])] {
        assert!(crate::release_token_order::consumes_the_producer(&json!({"needs": needs})));
    }
    assert!(!crate::release_token_order::consumes_the_producer(&json!({"needs": "gate"})));
}
