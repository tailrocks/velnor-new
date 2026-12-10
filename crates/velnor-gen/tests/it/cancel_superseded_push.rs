// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value as Json;
use velnor_gen::expected_with_notes;
use velnor_rust::LOCK_PATH;

use crate::facts::TestResult;
use crate::image_workflow::{edited, image};
use crate::pr_ci::render;
use crate::pr_ci_sim::{Event, other, pull};
use crate::push_groups::{Run, expanded, main_push, other_runs, run};

const FIRST: &str = "0.1.130";
const ENABLED: &str = "on_main = \"everything\"\n\n[ci]\ncancel_superseded_push = true\n";
const EXPLICIT_OFF: &str = "on_main = \"everything\"\n\n[ci]\ncancel_superseded_push = false\n";

fn ci_workflow(config: &str) -> Result<Json, Box<dyn std::error::Error>> {
    Ok(crate::yaml_tree::document(&render(
        FIRST,
        &format!("shape = \"lint-test\"\n{config}"),
    )?)?)
}

fn image_workflow(config: &str) -> Result<Json, Box<dyn std::error::Error>> {
    image_workflow_on("main", config)
}

fn image_workflow_on(branch: &str, config: &str) -> Result<Json, Box<dyn std::error::Error>> {
    let mut view = edited("image-plain", |text| {
        text.replacen(
            "default_branch = \"main\"\n",
            &format!("default_branch = \"{branch}\"\n{config}"),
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

fn config_refusal(config: &str, version: &str) -> Result<Option<String>, Box<dyn std::error::Error>> {
    let view = crate::base_save::pinned(version, &format!("shape = \"lint-test\"\n{config}"))?;
    Ok(expected_with_notes(&view).err().map(|error| error.to_string()))
}

const COVERAGE_RULE: &str = "needs on_main = \"everything\"";
const HELPER_RULE: &str = "0.1.130";

#[test]
fn the_key_is_accepted_only_with_on_main_everything_and_names_the_rule_that_refuses_it() -> TestResult {
    assert_eq!(config_refusal(ENABLED, FIRST)?, None);
    let everything_with_queue_skip = format!("{ENABLED}skip_push_after_merge_group = true\n");
    assert_eq!(config_refusal(&everything_with_queue_skip, FIRST)?, None);
    let queue_skip = "[ci]\nskip_push_after_merge_group = true\ncancel_superseded_push = true\n";
    let refused = [
        (
            "on_main affected",
            "[ci]\ncancel_superseded_push = true\n".to_owned(),
            FIRST,
            COVERAGE_RULE,
        ),
        (
            "a merge queue skip, which a direct push bypasses",
            queue_skip.to_owned(),
            FIRST,
            "a direct push that bypasses it",
        ),
        (
            "a merge queue skip with docs post_merge",
            format!("docs = \"post_merge\"\n{queue_skip}"),
            FIRST,
            COVERAGE_RULE,
        ),
        (
            "a merge queue skip with check_alone post_merge",
            format!("check_alone = \"post_merge\"\n{queue_skip}"),
            FIRST,
            COVERAGE_RULE,
        ),
        (
            "a helper before 0.1.130 with the key true",
            "on_main = \"everything\"\n\n[ci]\ncancel_superseded_push = true\n".to_owned(),
            "0.1.129",
            HELPER_RULE,
        ),
        (
            "a helper before 0.1.130 with the key false",
            "on_main = \"everything\"\n\n[ci]\ncancel_superseded_push = false\n".to_owned(),
            "0.1.129",
            HELPER_RULE,
        ),
    ];
    for (name, config, version, rule) in refused {
        let refusal = config_refusal(&config, version)?.ok_or_else(|| format!("{name} was accepted"))?;
        assert!(refusal.contains(rule), "{name}: {refusal}");
        assert_eq!(
            refusal.contains(COVERAGE_RULE),
            rule != HELPER_RULE,
            "{name}: {refusal}"
        );
    }
    Ok(())
}

#[test]
fn a_default_branch_that_is_not_main_is_the_one_whose_push_cancels() -> TestResult {
    let config = "on_main = \"everything\"\n\n[ci]\ncancel_superseded_push = true\n";
    let trunk = |event: Event| event.in_repository_with_default_branch("trunk");
    let push = |branch: &'static str, attempt: &'static str| {
        run(trunk(other("push", branch)), "100", attempt)
    };
    for (name, tree) in [
        ("ci", ci_workflow(&format!("default_branch = \"trunk\"\n{config}"))?),
        ("image", image_workflow_on("trunk", config)?),
    ] {
        assert!(cancels(&tree, &push("refs/heads/trunk", "1"))?, "{name}: trunk");
        assert!(!cancels(&tree, &push("refs/heads/trunk", "2"))?, "{name}: a re-run");
        assert!(!cancels(&tree, &push("refs/heads/main", "1"))?, "{name}: main is not the default");
    }
    Ok(())
}
