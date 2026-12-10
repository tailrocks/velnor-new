// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};

use crate::checks::{acquire_ids, assert_clean};
use crate::child::REDELIVERY_MS;
use crate::events::wait_for;
use crate::fixtures::{TestResult, WORKFLOW, push_offer, release_branch_host_toml};
use crate::harness::World;

const FAST_REDELIVERY: [(&str, &str); 1] = [(REDELIVERY_MS, "1500")];
const BUDGET: u64 = 90;
const CI: &str = ".github/workflows/ci.yml";
const RENAMED_CI: &str = ".github/workflows/ci.yml@release.yml";

fn admissions(world: &World) -> Vec<String> {
    world
        .child_stderr()
        .lines()
        .filter(|line| line.starts_with("source_admission="))
        .map(str::to_owned)
        .collect()
}

fn with_paths(mut offer: Value, run_path: &str, workflow_path: &str) -> Value {
    offer["run_path"] = json!(run_path);
    offer["workflow_path"] = json!(workflow_path);
    offer
}

fn refuses(
    test: &str,
    tag: &'static str,
    (offer, script): (Value, Value),
    expected: &str,
) -> TestResult<()> {
    let mut world = World::new(tag, 1, true)?;
    world.write_host_toml_text(&release_branch_host_toml()?)?;
    if !script.is_null() {
        world.script_refusals(&script)?;
    }
    world.queue_message(61, &[offer])?;
    world.spawn_controller(test, &FAST_REDELIVERY)?;
    wait_for("the admission verdict", BUDGET, || {
        admissions(&world).iter().any(|line| line == expected)
    });
    assert!(
        world.gh("acquire").is_empty(),
        "an offer whose workflow lookup failed was acquired"
    );
    assert!(world.gh("jit").is_empty());
    world.stop()?;
    assert_eq!(world.finish()?, "Ok(Shutdown)");
    assert_clean(&world, "1");
    Ok(())
}

fn failing_lookup(reply: &Value) -> Value {
    json!({"workflow.get": {"after_session": true, "replies": vec![reply.clone(); 40]}})
}

#[test]
fn a_server_error_on_the_workflow_lookup_defers_the_offer_and_never_launches() -> TestResult<()> {
    if let Some(root) = crate::child_root() {
        return crate::child::run(&root);
    }
    refuses(
        "source::workflow_lookup::a_server_error_on_the_workflow_lookup_defers_the_offer_and_never_launches",
        "T7a",
        (
            push_offer(1, 6101, "main", WORKFLOW),
            failing_lookup(&json!({"status": 500})),
        ),
        "source_admission=deferred reason=source_api_unavailable",
    )
}

#[test]
fn a_missing_workflow_on_the_lookup_refuses_the_offer_and_never_launches() -> TestResult<()> {
    if let Some(root) = crate::child_root() {
        return crate::child::run(&root);
    }
    refuses(
        "source::workflow_lookup::a_missing_workflow_on_the_lookup_refuses_the_offer_and_never_launches",
        "T7b",
        (
            push_offer(1, 6201, "main", WORKFLOW),
            failing_lookup(&json!({"status": 404})),
        ),
        "source_admission=blocked reason=source_mismatch",
    )
}

#[test]
fn an_unreadable_workflow_lookup_defers_the_offer_and_never_launches() -> TestResult<()> {
    if let Some(root) = crate::child_root() {
        return crate::child::run(&root);
    }
    refuses(
        "source::workflow_lookup::an_unreadable_workflow_lookup_defers_the_offer_and_never_launches",
        "T7c",
        (
            push_offer(1, 6301, "main", WORKFLOW),
            failing_lookup(&json!({"raw": "not json"})),
        ),
        "source_admission=deferred reason=source_response_unreadable",
    )
}

#[test]
fn a_workflow_id_that_now_names_a_different_file_is_refused_renamed_or_replaced() -> TestResult<()>
{
    if let Some(root) = crate::child_root() {
        return crate::child::run(&root);
    }
    refuses(
        "source::workflow_lookup::a_workflow_id_that_now_names_a_different_file_is_refused_renamed_or_replaced",
        "T7d",
        (
            with_paths(
                push_offer(1, 6401, "main", WORKFLOW),
                ".github/workflows/other.yml",
                CI,
            ),
            Value::Null,
        ),
        "source_admission=blocked reason=source_mismatch",
    )
}

#[test]
fn a_file_named_like_the_release_branch_is_not_launched_as_the_approved_workflow() -> TestResult<()>
{
    if let Some(root) = crate::child_root() {
        return crate::child::run(&root);
    }
    refuses(
        "source::workflow_lookup::a_file_named_like_the_release_branch_is_not_launched_as_the_approved_workflow",
        "T7e",
        (
            with_paths(
                push_offer(1, 6501, "release.yml", WORKFLOW),
                RENAMED_CI,
                RENAMED_CI,
            ),
            Value::Null,
        ),
        "source_admission=blocked reason=source_mismatch",
    )
}

#[test]
fn the_approved_workflow_on_the_release_branch_is_launched_with_its_revision_appended()
-> TestResult<()> {
    if let Some(root) = crate::child_root() {
        return crate::child::run(&root);
    }
    let test = "source::workflow_lookup::the_approved_workflow_on_the_release_branch_is_launched_with_its_revision_appended";
    let mut world = World::new("T7f", 1, true)?;
    world.write_host_toml_text(&release_branch_host_toml()?)?;
    let offer = with_paths(push_offer(1, 6601, "release.yml", WORKFLOW), RENAMED_CI, CI);
    world.queue_message(61, &[offer])?;
    world.spawn_controller(test, &FAST_REDELIVERY)?;
    wait_for("the offer to be acquired", BUDGET, || {
        acquire_ids(&world) == ["1"]
    });
    assert!(!world.gh("workflow.get").is_empty());
    world.stop()?;
    assert_eq!(world.finish()?, "Ok(Shutdown)");
    assert_clean(&world, "1");
    Ok(())
}
