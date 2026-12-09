// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::process::Command;

use serde_json::{Value, json};
use velnor_render::PRIVILEGED_SHELL;

use crate::facts::TestResult;
use crate::release_fixture::APP_MINT_FLOOR;
use crate::release_token_order::handoff_holds_the_key_and_token_only_in_the_private_sources_job as invariant;
use crate::release_token_probes::refuses;
use crate::release_token_order_probes::{checkout, clean, fetch, helper, inside_window, mint, trusting, workflow};
use crate::release_token_pin::{CONTAINER, ENV_REACHES, NOT_DROPPED, Rendered, SHELL_NOT_PINNED};
use crate::release_yml_private::rendered_release_at;

fn producer(rendered: &mut Rendered) -> &mut Value {
    &mut rendered.workflow["jobs"]["private-sources"]
}

#[test]
fn release_token_order_refuses_a_bash_func_env_key_at_any_level() {
    let key = json!({"BASH_FUNC_velnor-ci%%": "() { echo HIJACKED; }"});
    let mut window = inside_window(helper());
    window.workflow["jobs"]["private-sources"]["steps"][2]["env"] = key.clone();
    refuses(invariant(&window), ENV_REACHES, "case");
    let mut job = clean();
    producer(&mut job)["env"] = json!({"bash_func_x%%": "() { :; }"});
    refuses(invariant(&job), ENV_REACHES, "case");
    let mut top = clean();
    top.workflow["env"] = key;
    refuses(invariant(&top), ENV_REACHES, "case");
}

#[test]
fn release_token_order_refuses_a_plain_bash_step_in_the_producer_job() {
    let mut workflow = clean();
    let tail = json!({"name": "Report", "run": "echo done", "shell": "bash"});
    producer(&mut workflow)["steps"]
        .as_array_mut()
        .into_iter()
        .for_each(|steps| steps.push(tail.clone()));
    refuses(invariant(&workflow), SHELL_NOT_PINNED, "case");
}

#[test]
fn release_token_order_refuses_a_producer_job_without_the_privileged_shell() {
    let mut none = clean();
    none.workflow.as_object_mut().into_iter().for_each(|map| drop(map.remove("defaults")));
    refuses(invariant(&none), SHELL_NOT_PINNED, "case");
    let mut other = clean();
    producer(&mut other)["defaults"] = json!({"run": {"shell": "bash -e {0}"}});
    refuses(invariant(&other), SHELL_NOT_PINNED, "case");
}

#[test]
fn release_token_order_accepts_the_privileged_shell_at_job_or_step_level() {
    let mut job = clean();
    job.workflow.as_object_mut().into_iter().for_each(|map| drop(map.remove("defaults")));
    producer(&mut job)["defaults"] = json!({"run": {"shell": PRIVILEGED_SHELL}});
    assert!(invariant(&job).is_ok());
    let mut step = clean();
    step.workflow["defaults"] = json!({"run": {"shell": "bash"}});
    let mut shelled = Vec::new();
    for at in 0..3 {
        step.workflow["jobs"]["private-sources"]["steps"][at]["shell"] = json!(PRIVILEGED_SHELL);
        shelled.push(step.workflow["jobs"]["private-sources"]["steps"][at].clone());
    }
    step.trusted = trusting(&shelled);
    assert!(invariant(&step).is_ok());
}

#[test]
fn release_token_order_refuses_a_producer_container_or_services() {
    for (key, value) in [
        ("container", json!({"image": "x", "env": {"PATH": "/tmp/evil"}})),
        ("container", json!("ubuntu")),
        ("services", json!({"db": {"image": "postgres"}})),
    ] {
        let mut workflow = clean();
        producer(&mut workflow)[key] = value;
        refuses(invariant(&workflow), CONTAINER, "{key}");
    }
}

#[test]
fn release_token_order_counts_a_whole_steps_context_as_consuming_every_token_unless_generated() {
    for reference in ["${{ toJSON(steps) }}", "${{ steps[format('{0}', 'private-token')].outputs.token }}", "${{ steps }}"] {
        let late = json!({"run": "cargo build", "env": {"T": reference}});
        let workflow = workflow(&[checkout(), mint("private-token"), fetch("private-token"), late], &[json!({"run": "cargo build"})]);
        refuses(invariant(&workflow), NOT_DROPPED, "{reference}");
    }
    let reader = json!({"run": "velnor-ci report", "env": {"T": "${{ toJSON(steps) }}"}});
    let mut generated = workflow(&[checkout(), mint("private-token"), fetch("private-token"), reader.clone()], &[json!({"run": "cargo build"})]);
    generated.trusted = trusting(&[reader]);
    assert!(invariant(&generated).is_ok());
}

#[test]
fn the_rendered_release_shell_stops_a_step_at_its_first_failing_command() -> TestResult {
    let release = rendered_release_at(APP_MINT_FLOOR, true)?;
    let shell = release.workflow["defaults"]["run"]["shell"]
        .as_str()
        .ok_or("the release has no default shell")?;
    assert_eq!(shell, PRIVILEGED_SHELL);
    let mut words = shell.split_whitespace().filter(|word| *word != "{0}");
    let program = words.next().ok_or("no shell program")?;
    let output = Command::new(if program == "bash" { "/bin/bash" } else { program })
        .args(words)
        .args(["-c", "false\necho AFTER"])
        .env_clear()
        .output()?;
    assert!(!output.status.success(), "{:?}", output.status);
    assert!(!String::from_utf8_lossy(&output.stdout).contains("AFTER"));
    Ok(())
}
