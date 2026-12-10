// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value as Json;
use velnor_gen::expected_with_notes;
use velnor_rust::LOCK_PATH;

use crate::facts::TestResult;
use crate::image_workflow::{edited, image};
use crate::pr_ci::render;
use crate::pr_ci_sim::{other, pull};
use crate::push_groups::{Run, expanded, main_push, other_runs, run};

const FIRST: &str = "0.1.130";
const ENABLED: &str = "on_main = \"everything\"\n\n[ci]\ncancel_superseded_push = true\n";
const QUEUE: &str = "[ci]\nskip_push_after_merge_group = true\ncancel_superseded_push = true\n";
const EXPLICIT_OFF: &str = "on_main = \"everything\"\n\n[ci]\ncancel_superseded_push = false\n";

fn ci_workflow(config: &str) -> Result<Json, Box<dyn std::error::Error>> {
    Ok(crate::yaml_tree::document(&render(
        FIRST,
        &format!("shape = \"lint-test\"\n{config}"),
    )?)?)
}

fn image_workflow(config: &str) -> Result<Json, Box<dyn std::error::Error>> {
    let mut view = edited("image-plain", |text| {
        text.replacen(
            "default_branch = \"main\"\n",
            &format!("default_branch = \"main\"\n{config}"),
            1,
        )
    })?;
    let lock = String::from_utf8(view.files.remove(&LOCK_PATH).ok_or("no lock")?)?;
    view.files
        .insert(LOCK_PATH, lock.replacen("0.1.116", FIRST, 1).into_bytes());
    image(&view)
}

fn cancels(tree: &Json, run: &Run) -> Result<bool, Box<dyn std::error::Error>> {
    Ok(expanded(tree, "/concurrency/cancel-in-progress", run)? == "true")
}

fn superseding() -> Vec<(&'static str, Run, bool)> {
    vec![
        ("the first attempt of a push to main", main_push("100", "1"), true),
        ("a re-run of a push to main", main_push("100", "2"), false),
        (
            "a push to another branch",
            run(other("push", "refs/heads/other"), "101", "1"),
            false,
        ),
        (
            "a push of a tag",
            run(other("push", "refs/tags/v1"), "102", "1"),
            false,
        ),
        ("a pull request", run(pull(false, &[]), "103", "1"), true),
        (
            "a merge group",
            run(
                other("merge_group", "refs/heads/gh-readonly-queue/main/pr-7-abc"),
                "104",
                "1",
            ),
            false,
        ),
    ]
}

#[test]
fn only_the_first_attempt_of_a_default_branch_push_cancels_the_run_in_progress_in_ci_and_image()
-> TestResult {
    let scheduled = vec![
        (
            "a scheduled run",
            run(other("schedule", "refs/heads/main"), "105", "1"),
            false,
        ),
        (
            "a dispatched run",
            run(other("workflow_dispatch", "refs/heads/main"), "106", "1"),
            false,
        ),
    ];
    let ci = ci_workflow(ENABLED)?;
    for (name, run, expected) in superseding().into_iter().chain(scheduled) {
        assert_eq!(cancels(&ci, &run)?, expected, "ci: {name}");
    }
    let image = image_workflow(ENABLED)?;
    for (name, run, expected) in superseding() {
        assert_eq!(cancels(&image, &run)?, expected, "image: {name}");
    }
    Ok(())
}

#[test]
fn without_the_key_no_push_cancels_a_run() -> TestResult {
    let workflows = [
        ("omitted", ci_workflow("")?, image_workflow("")?),
        (
            "false",
            ci_workflow(EXPLICIT_OFF)?,
            image_workflow(EXPLICIT_OFF)?,
        ),
        (
            "omitted under on_main everything",
            ci_workflow("on_main = \"everything\"\n")?,
            image_workflow("on_main = \"everything\"\n")?,
        ),
    ];
    for (setting, ci, image) in workflows {
        for (name, run, _) in superseding() {
            if run.event.name == "push" {
                assert!(!cancels(&ci, &run)?, "ci {setting}: {name}");
                assert!(!cancels(&image, &run)?, "image {setting}: {name}");
            }
        }
    }
    Ok(())
}

#[test]
fn cancelled_pushes_never_share_a_group_with_a_rerun_and_still_share_one_with_each_other()
-> TestResult {
    for (name, tree) in [
        ("ci", ci_workflow(ENABLED)?),
        ("image", image_workflow(ENABLED)?),
    ] {
        let group = |run: &Run| expanded(&tree, "/concurrency/group", run);
        assert_eq!(
            group(&main_push("99", "1"))?,
            group(&main_push("100", "1"))?,
            "{name}"
        );
        for (other, run) in other_runs() {
            assert_ne!(
                group(&main_push("100", "1"))?,
                group(&run)?,
                "{name}: {other}"
            );
        }
    }
    Ok(())
}

#[test]
fn the_merge_queue_alternative_cancels_a_superseded_push_too() -> TestResult {
    for (name, tree) in [
        ("ci", ci_workflow(QUEUE)?),
        ("image", image_workflow(QUEUE)?),
    ] {
        assert!(cancels(&tree, &main_push("100", "1"))?, "{name}");
        assert!(!cancels(&tree, &main_push("100", "2"))?, "{name}");
    }
    Ok(())
}

fn config_refusal(config: &str, version: &str) -> Result<Option<String>, Box<dyn std::error::Error>> {
    let view = crate::base_save::pinned(version, &format!("shape = \"lint-test\"\n{config}"))?;
    Ok(expected_with_notes(&view).err().map(|error| error.to_string()))
}

#[test]
fn the_key_is_refused_unless_a_cancelled_push_leaves_nothing_unchecked() -> TestResult {
    let affected = config_refusal("[ci]\ncancel_superseded_push = true\n", FIRST)?
        .ok_or("on_main = affected without the merge queue skip accepted the key")?;
    assert!(affected.contains("cancel_superseded_push"), "{affected}");
    for config in [ENABLED, QUEUE] {
        assert_eq!(config_refusal(config, FIRST)?, None, "{config}");
    }
    for deferred in ["docs = \"post_merge\"\n", "check_alone = \"post_merge\"\n"] {
        let config = format!(
            "{deferred}[ci]\nskip_push_after_merge_group = true\ncancel_superseded_push = true\n"
        );
        let refusal = config_refusal(&config, FIRST)?
            .ok_or("a post_merge check that only a push runs was accepted with the queue skip")?;
        assert!(refusal.contains("cancel_superseded_push"), "{deferred}: {refusal}");
    }
    for value in ["true", "false"] {
        let config = format!("on_main = \"everything\"\n\n[ci]\ncancel_superseded_push = {value}\n");
        assert!(
            config_refusal(&config, "0.1.129")?.is_some(),
            "the helper before 0.1.130 cannot parse the key, even with the value {value}"
        );
    }
    Ok(())
}
