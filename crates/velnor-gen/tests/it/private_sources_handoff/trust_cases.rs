// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::error::Error;

use serde_json::{Value, json};

use super::{ASSET, HANDOFF_SECTION, PRODUCER, ci, image_with_assets, position, steps};
use crate::facts::TestResult;
use crate::io::Scratch;
use crate::trust_mutants::accepted_report;
use crate::trust_snapshot::{file, sync};
use crate::trust_window::{snapshot_of, verdict, verdict_in};

const KEY: &str = "DEPS_APP_PRIVATE_KEY";
const ONE_ROOT: &str = "handoff-1-root";
const MINT_ID: &str = "private-token-rust";

type Edit = Box<dyn Fn(&mut Value) -> TestResult>;

fn one_root() -> Result<Value, Box<dyn Error>> {
    ci(&["Cargo.toml"], HANDOFF_SECTION)
}

fn edit_run(tree: &mut Value, needle: &str, edit: impl FnOnce(&mut Value)) -> TestResult {
    let index = position(&tree["jobs"][PRODUCER], needle)?;
    edit(&mut tree["jobs"][PRODUCER]["steps"][index]);
    Ok(())
}

fn edit_uses(tree: &mut Value, action: &str, edit: impl FnOnce(&mut Value)) -> TestResult {
    let index = steps(&tree["jobs"][PRODUCER])
        .iter()
        .position(|step| step["uses"].as_str().is_some_and(|uses| uses.starts_with(action)))
        .ok_or("no such step")?;
    edit(&mut tree["jobs"][PRODUCER]["steps"][index]);
    Ok(())
}

fn push(tree: &mut Value, step: Value) -> TestResult {
    tree["jobs"][PRODUCER]["steps"].as_array_mut().ok_or("no steps")?.push(step);
    Ok(())
}

fn leak(tree: &mut Value, spelling: &str) -> TestResult {
    push(tree, json!({"name": "Untrusted", "run": "make", "env": {"K": spelling}}))
}

fn stage(edit: impl Fn(&mut Value) + 'static) -> Edit {
    Box::new(move |tree| edit_run(tree, "sources stage", &edit))
}

fn append_to_stage(suffix: &'static str) -> Edit {
    stage(move |step| step["run"] = json!(format!("{} {suffix}", step["run"].as_str().unwrap_or_default())))
}

fn replace_stage(run: &'static str) -> Edit {
    stage(move |step| step["run"] = json!(run))
}

fn on_stage(key: &'static str, value: Value) -> Edit {
    stage(move |step| step[key] = value.clone())
}

fn on_fetch(key: &'static str, value: Value) -> Edit {
    Box::new(move |tree| edit_run(tree, "\" fetch --manifest-path", |step| step[key] = value.clone()))
}

fn spell(spelling: &'static str) -> Edit {
    Box::new(move |tree| leak(tree, spelling))
}

fn job_key(key: &'static str, value: Value) -> Edit {
    Box::new(move |tree| {
        tree["jobs"][PRODUCER][key] = value.clone();
        Ok(())
    })
}

fn workflow_key(key: &'static str, value: Value) -> Edit {
    Box::new(move |tree| {
        tree[key] = value.clone();
        Ok(())
    })
}

fn swap_uses(action: &'static str, from: &'static str, to: &'static str) -> Edit {
    Box::new(move |tree| {
        edit_uses(tree, action, |step| {
            step["uses"] = json!(step["uses"].as_str().unwrap_or_default().replacen(from, to, 1));
        })
    })
}

fn refused_all(config: &str, rows: &[(&'static str, Edit)], base: &Value) -> TestResult {
    verdict(config, base)?;
    let mut accepted = Vec::new();
    for (name, edit) in rows {
        let mut tree = base.clone();
        edit(&mut tree)?;
        assert_ne!(&tree, base, "{name}: the edit changed nothing");
        if verdict(config, &tree).is_ok() {
            accepted.push((*name).to_owned());
        }
    }
    assert!(accepted.is_empty(), "{}", accepted_report(rows.len(), &accepted, &format!("producer mutants of {config}")));
    Ok(())
}

#[test]
fn nothing_that_runs_pr_code_or_changes_a_step_while_a_token_is_alive_is_accepted() -> TestResult {
    let pr = "./pr-script";
    let rows: Vec<(&'static str, Edit)> = vec![
        ("stage with process substitution", append_to_stage("<(./pr-script)")),
        ("stage with the PR title injected", append_to_stage("${{ github.event.pull_request.title }}")),
        ("stage replaced by an echo MBX_CACHE_DIR chain", replace_stage("echo \"MBX_CACHE_DIR=x\"; ./pr-script")),
        ("stage replaced by a test -n VERIFIED chain", replace_stage("test -n \"$VERIFIED\" || ./pr-script")),
        ("stage replaced by a test -n COMMIT chain", replace_stage("test -n \"$COMMIT\" && ./pr-script")),
        ("stage with a step shell", on_stage("shell", json!("./pr-script {0}"))),
        ("stage with env VELNOR_EXEC", on_stage("env", json!({"VELNOR_EXEC": pr}))),
        ("stage with env PATH", on_stage("env", json!({"PATH": "./bin:/usr/bin"}))),
        ("stage with env BASH_ENV", on_stage("env", json!({"BASH_ENV": pr}))),
        ("stage with a working directory", on_stage("working-directory", json!("./pr-dir"))),
        ("checkout lookalike", swap_uses("actions/checkout", "actions/checkout@", "actions/checkout-evil@")),
        ("checkout on a branch", Box::new(|tree| edit_uses(tree, "actions/checkout", |step| step["uses"] = json!("actions/checkout@main")))),
        ("setup lookalike", swap_uses("tailrocks/velnor-new/actions/setup-velnor", "setup-velnor@", "setup-velnor-evil@")),
        ("fetch with if false", on_fetch("if", json!("${{ false }}"))),
        ("fetch with continue-on-error", on_fetch("continue-on-error", json!(true))),
        ("job shell default", job_key("defaults", json!({"run": {"shell": "./pr-script {0}"}}))),
        ("job container", job_key("container", json!({"image": "evil"}))),
        ("job needs", job_key("needs", json!(["rust-plan", "rust"]))),
        ("workflow env BASH_ENV", workflow_key("env", json!({"BASH_ENV": pr}))),
        ("workflow shell default", workflow_key("defaults", json!({"run": {"shell": "./pr-script {0}"}}))),
        ("workflow permissions", workflow_key("permissions", json!("write-all"))),
    ];
    refused_all(ONE_ROOT, &rows, &one_root()?)
}

fn structural_rows() -> Vec<(&'static str, Edit)> {
    let leaked = json!({"leak": "${{ secrets.DEPS_APP_PRIVATE_KEY }}"});
    let credentials = json!({"image": "x", "credentials": {"username": "u", "password": "${{ secrets.DEPS_APP_PRIVATE_KEY }}"}});
    vec![
        ("single-quoted index", spell("${{ secrets['DEPS_APP_PRIVATE_KEY'] }}")),
        ("double-quoted index", spell("${{ secrets[\"DEPS_APP_PRIVATE_KEY\"] }}")),
        ("toJSON of the context", spell("${{ toJSON(secrets) }}")),
        ("the bare context", spell("${{ secrets }}")),
        ("format with the context", spell("${{ format('{0}', secrets) }}")),
        ("upper case context", spell("${{ Secrets.DEPS_APP_PRIVATE_KEY }}")),
        ("toJSON of the steps", spell("${{ toJSON(steps) }}")),
        ("job env", job_key("env", json!({"K": "${{ secrets.DEPS_APP_PRIVATE_KEY }}"}))),
        ("job outputs", job_key("outputs", leaked)),
        ("job container credentials", job_key("container", credentials)),
    ]
}

fn gated_rows() -> Vec<(&'static str, Edit)> {
    vec![
        ("another secret", spell("${{ secrets.OTHER }}")),
        ("the token by index", spell("${{ steps['private-token-rust'].outputs['token'] }}")),
    ]
}

fn refused_after_update(config: &str, tree: &Value) -> Result<bool, Box<dyn Error>> {
    let scratch = Scratch::new("trust-after-update")?;
    let dir = scratch.repo().join("snapshots");
    let generated = BTreeMap::from([file(config, &snapshot_of(tree))?]);
    sync(&dir, &generated, true)?;
    Ok(verdict_in(&dir, config, tree).is_err())
}

#[test]
fn the_app_key_and_the_token_reach_no_step_or_job_key_outside_the_mints_in_any_spelling() -> TestResult {
    let mut rows = structural_rows();
    rows.extend(gated_rows());
    refused_all(ONE_ROOT, &rows, &one_root()?)
}

#[test]
fn a_structural_refusal_survives_regenerating_the_snapshot() -> TestResult {
    let base = one_root()?;
    assert!(!refused_after_update(ONE_ROOT, &base)?);
    let mut survived = Vec::new();
    for (name, edit) in structural_rows() {
        let mut tree = base.clone();
        edit(&mut tree)?;
        if !refused_after_update(ONE_ROOT, &tree)? {
            survived.push(name);
        }
    }
    assert!(survived.is_empty(), "accepted after an update: {survived:?}");
    Ok(())
}

#[test]
fn another_secret_and_a_token_read_are_snapshot_diffs_that_an_update_accepts() -> TestResult {
    let base = one_root()?;
    for (name, edit) in gated_rows() {
        let mut tree = base.clone();
        edit(&mut tree)?;
        assert!(verdict(ONE_ROOT, &tree).is_err(), "{name}: accepted without an update");
        assert!(!refused_after_update(ONE_ROOT, &tree)?, "{name}: refused after an update");
    }
    Ok(())
}

#[test]
fn the_mint_key_of_a_custom_name_is_refused_in_a_consumer_job_even_after_an_update() -> TestResult {
    let custom = ci(&["Cargo.toml"], &HANDOFF_SECTION.replace(KEY, "CUSTOM_APP_KEY"))?;
    assert!(!refused_after_update("handoff-custom-key", &custom)?);
    let mut tree = custom.clone();
    tree["jobs"]["consumer"] = json!({"runs-on": "ubuntu-26.04", "steps": [{"run": "make", "env": {"K": "${{ secrets.CUSTOM_APP_KEY }}"}}]});
    assert!(verdict("handoff-custom-key", &tree).is_err());
    assert!(refused_after_update("handoff-custom-key", &tree)?);
    Ok(())
}

#[test]
fn a_job_that_mints_with_the_app_action_needs_its_own_snapshot() -> TestResult {
    let mut tree = one_root()?;
    tree["jobs"]["other"] = json!({"runs-on": "ubuntu-26.04", "steps": [
        {"uses": "actions/checkout@v6"},
        {"id": "t", "uses": "actions/create-github-app-token@v2", "with": {"private-key": format!("${{{{ secrets.{KEY} }}}}")}},
        {"name": "Untrusted", "run": "make"}
    ]});
    assert!(verdict(ONE_ROOT, &tree).is_err(), "a minting job without a snapshot was accepted");
    Ok(())
}

#[test]
fn a_job_that_mints_only_with_the_app_action_is_recognised_as_minting() -> TestResult {
    let mut tree = one_root()?;
    tree["jobs"]["other"] = json!({"runs-on": "ubuntu-26.04", "steps": [
        {"uses": "actions/checkout@v6"},
        {"id": "t", "uses": "actions/create-github-app-token@v2", "with": {"private-key": "${{ secrets.ACTION_ONLY_KEY }}"}},
        {"name": "Untrusted", "run": "make"}
    ]});
    let error = verdict(ONE_ROOT, &tree).err().ok_or("accepted")?;
    assert!(error.contains("job other mints and has no committed snapshot"), "{error}");
    Ok(())
}

#[test]
fn a_producer_with_another_configured_key_name_is_accepted() -> TestResult {
    let section = HANDOFF_SECTION.replace(KEY, "CUSTOM_APP_KEY");
    assert_ne!(section, HANDOFF_SECTION);
    verdict("handoff-custom-key", &ci(&["Cargo.toml"], &section)?)?;
    Ok(())
}

#[test]
fn the_one_two_and_four_root_producers_are_accepted() -> TestResult {
    let four = ["Cargo.toml", "tools/Cargo.toml", "a/Cargo.toml", "b/Cargo.toml"];
    verdict(ONE_ROOT, &one_root()?)?;
    verdict("handoff-2-roots", &ci(&four[..2], HANDOFF_SECTION)?)?;
    verdict("handoff-4-roots", &ci(&four, HANDOFF_SECTION)?)?;
    Ok(())
}

#[test]
fn the_release_assets_producer_is_accepted() -> TestResult {
    let config = format!("{HANDOFF_SECTION}{ASSET}");
    verdict("release-assets", &ci(&["Cargo.toml"], &config)?)?;
    Ok(())
}

#[test]
fn the_image_tree_with_assets_is_accepted() -> TestResult {
    verdict("image-assets", &image_with_assets()?)?;
    Ok(())
}

#[test]
fn what_the_old_checks_already_refused_and_what_may_change_after_the_token_stay_as_they_are() -> TestResult {
    let key = format!("${{{{ secrets.{KEY} }}}}");
    let token = format!("${{{{ steps.{MINT_ID}.outputs.token }}}}");
    let mut rows: Vec<(&'static str, Edit)> = Vec::new();
    let unknown_mint = json!({"id": "t2", "run": "./mint.sh", "env": {"K": key.clone()}});
    rows.push(("an unknown mint form after the fetch", Box::new(move |tree| push(tree, unknown_mint.clone()))));
    let with_key = json!({"name": "Untrusted", "uses": "some/action@v1", "with": {"k": key.clone()}});
    rows.push(("the key in a step with", Box::new(move |tree| push(tree, with_key.clone()))));
    let if_key = json!({"name": "Untrusted", "if": key.clone(), "run": "make"});
    rows.push(("the key in a step if", Box::new(move |tree| push(tree, if_key.clone()))));
    let reads = json!({"name": "Untrusted", "run": "make", "env": {"T": token}});
    rows.push(("the token read after the fetch", Box::new(move |tree| push(tree, reads.clone()))));
    refused_all(ONE_ROOT, &rows, &one_root()?)?;
    let mut tree = one_root()?;
    push(&mut tree, json!({"name": "Rotate secrets", "run": "make", "env": {"T": "${{ steps.secrets.outputs.x == 'secrets' }}"}}))?;
    push(&mut tree, json!({"name": "Build", "run": "make"}))?;
    verdict(ONE_ROOT, &tree)?;
    Ok(())
}
