// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use serde_json::{Value, json};

use crate::facts::TestResult;
use crate::trust_configs::built;
use crate::io_trust_window::{mints, reads_secret, steps, verdict};

fn tree(name: &str) -> Result<Value, Box<dyn Error>> {
    built()?
        .into_iter()
        .find(|(found, _)| found == name)
        .map(|(_, tree)| tree)
        .ok_or_else(|| format!("no config {name}").into())
}

fn refusal(config: &str, tree: &Value) -> Result<String, Box<dyn Error>> {
    verdict(config, tree).err().ok_or_else(|| format!("{config}: accepted").into())
}

fn producer(tree: &mut Value) -> Result<&mut Vec<Value>, Box<dyn Error>> {
    Ok(tree["jobs"]["private-sources"]["steps"].as_array_mut().ok_or("no producer steps")?)
}

fn position(tree: &mut Value, needle: &str) -> Result<usize, Box<dyn Error>> {
    producer(tree)?
        .iter()
        .position(|step| step["run"].as_str().is_some_and(|run| run.contains(needle)))
        .ok_or_else(|| format!("no step runs {needle}").into())
}

fn unrecognised_mint(key: &str) -> Value {
    json!({"id": "private-token-rust", "name": "Mint", "run": "./mint.sh", "env": {"K": format!("${{{{ secrets.{key} }}}}")}})
}

#[test]
fn an_unrecognised_mint_that_holds_the_app_key_is_refused_in_a_tree_with_no_recognised_mint() -> TestResult {
    let mut tree = tree("handoff-custom-key")?;
    let mint = position(&mut tree, "app-token")?;
    producer(&mut tree)?[mint] = unrecognised_mint("CUSTOM_APP_KEY");
    assert!(
        tree["jobs"].as_object().into_iter().flatten().all(|(_, job)| !steps(job).iter().any(mints)),
        "the tree still has a recognised mint"
    );
    let message = refusal("handoff-custom-key", &tree)?;
    assert!(message.contains("reads the mint secret custom_app_key outside a mint"), "{message}");
    Ok(())
}

#[test]
fn the_app_key_in_a_job_key_is_refused_in_a_tree_with_no_recognised_mint() -> TestResult {
    let mut tree = tree("handoff-custom-key")?;
    let mint = position(&mut tree, "app-token")?;
    producer(&mut tree)?[mint] = json!({"id": "private-token-rust", "run": "./mint.sh"});
    tree["jobs"]["private-sources"]["env"] = json!({"K": "${{ secrets.CUSTOM_APP_KEY }}"});
    let message = refusal("handoff-custom-key", &tree)?;
    assert!(message.contains("reads the mint secret custom_app_key outside a mint"), "{message}");
    Ok(())
}

#[test]
fn a_change_to_the_workflow_concurrency_is_a_snapshot_diff() -> TestResult {
    let mut tree = tree("handoff-1-root")?;
    tree["concurrency"] = json!({"group": "shared", "cancel-in-progress": false});
    let message = refusal("handoff-1-root", &tree)?;
    assert!(message.contains("workflow"), "{message}");
    Ok(())
}

#[test]
fn the_seal_step_running_a_repository_script_is_refused() -> TestResult {
    let mut tree = tree("handoff-1-root")?;
    let seal = position(&mut tree, "sources seal")?;
    producer(&mut tree)?[seal]["run"] = json!("bash scripts/seal.sh --into x");
    refusal("handoff-1-root", &tree)?;
    Ok(())
}

#[test]
fn a_repository_script_appended_after_the_seal_is_refused() -> TestResult {
    let mut tree = tree("handoff-1-root")?;
    producer(&mut tree)?.push(json!({"name": "Post", "run": "bash scripts/post-handoff.sh"}));
    refusal("handoff-1-root", &tree)?;
    Ok(())
}

#[test]
fn a_repository_script_between_the_fetch_and_the_seal_is_refused() -> TestResult {
    let mut tree = tree("handoff-1-root")?;
    let seal = position(&mut tree, "sources seal")?;
    producer(&mut tree)?.insert(seal, json!({"name": "Post", "run": "bash scripts/post-handoff.sh"}));
    refusal("handoff-1-root", &tree)?;
    Ok(())
}

#[test]
fn a_secret_in_a_build_job_is_refused() -> TestResult {
    let mut tree = tree("release-plz-handoff")?;
    let build = tree["jobs"]["build-app-linux-x64"]["steps"].as_array_mut().ok_or("no build job")?;
    build.push(json!({"run": "echo ${{ secrets.DEPS_APP_KEY }}"}));
    refusal("release-plz-handoff", &tree)?;
    Ok(())
}

#[test]
fn a_new_job_that_reads_any_secret_needs_its_own_snapshot() -> TestResult {
    let mut tree = tree("handoff-1-root")?;
    tree["jobs"]["extra"] = json!({"runs-on": "ubuntu-26.04", "steps": [{"run": "make", "env": {"T": "${{ secrets.OTHER }}"}}]});
    let message = refusal("handoff-1-root", &tree)?;
    assert!(message.contains("job extra"), "{message}");
    Ok(())
}

#[test]
fn a_step_appended_to_any_job_that_reads_a_secret_is_refused() -> TestResult {
    let mut holders = 0;
    let mut accepted = Vec::new();
    for (config, tree) in built()? {
        for (id, job) in tree["jobs"].as_object().into_iter().flatten() {
            if !reads_secret(job) {
                continue;
            }
            holders += 1;
            let mut next = tree.clone();
            if let Some(list) = next["jobs"][id.as_str()]["steps"].as_array_mut() {
                list.push(json!({"name": "Untrusted", "run": "bash scripts/untrusted.sh"}));
            }
            if verdict(&config, &next).is_ok() {
                accepted.push(format!("{config} {id}"));
            }
        }
    }
    assert!(holders > 10, "{holders}");
    assert!(accepted.is_empty(), "{} of {holders} secret-holding jobs accepted a step: {accepted:?}", accepted.len());
    Ok(())
}

#[test]
fn secrets_inherit_in_a_tree_that_holds_the_app_key_is_refused() -> TestResult {
    let mut tree = tree("handoff-1-root")?;
    tree["jobs"]["inheriting"] = json!({"uses": "./.github/workflows/other.yml", "secrets": "inherit"});
    let message = refusal("handoff-1-root", &tree)?;
    assert!(message.contains("inheriting: the job inherits every secret"), "{message}");
    Ok(())
}

#[test]
fn a_mixed_case_mint_secret_in_a_non_minting_job_is_refused() -> TestResult {
    let mut tree = tree("handoff-1-root")?;
    tree["jobs"]["consumer"] = json!({"runs-on": "ubuntu-26.04", "steps": [{"run": "make", "env": {"K": "${{ secrets.Deps_App_Private_Key }}"}}]});
    let message = refusal("handoff-1-root", &tree)?;
    assert!(message.contains("reads the mint secret deps_app_private_key outside a mint"), "{message}");
    Ok(())
}
