// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::fs;

use velnor_gen::{GenerateError, expected_files, release_ruleset, release_ruleset_drift};
use velnor_model::helper_gates::VERDICT_RECORD_HELPER;
use velnor_model::RELEASE_WORKFLOW_PATH;
use velnor_rust::LOCK_PATH;

use crate::golden::samples;
use crate::release_family_fixture::{generate, tools_like};
use crate::release_fixture::{APP, LOCK, jobs, release_view, steps};
use crate::release_unguarded::expected_release;
use crate::release_yml_binaries::job;
use crate::step_refs_sweep::gate_patch;
use crate::yaml_tree::{Node, parse};

type TestResult = Result<(), Box<dyn Error>>;

const CUSTOM: &str = "release_app_slug = \"jackin-release\"\n";
const RECOVERY_TOKEN: &str = "VELNOR_RELEASE_RECOVERY_TOKEN";

fn pin() -> Result<String, Box<dyn Error>> {
    Ok(format!("0.1.{}", gate_patch("release_app_slug")?.max(VERDICT_RECORD_HELPER.patch())))
}

fn tree(config: &str) -> Result<Node, Box<dyn Error>> {
    let mut view = release_view(&[APP], Some(config))?;
    view.files
        .insert(LOCK_PATH, LOCK.replace("0.1.81", &pin()?).into_bytes());
    let text = expected_release(&view)?
        .remove(&RELEASE_WORKFLOW_PATH)
        .ok_or("no release.yml")?;
    Ok(parse(&text)?)
}

fn app_arguments(job: &Node, command: &str) -> Vec<String> {
    steps(job)
        .iter()
        .filter_map(|step| step.get("run").and_then(Node::text))
        .filter(|run| run.contains(command))
        .flat_map(|run| run.split_whitespace())
        .filter(|word| word.starts_with("--app="))
        .map(str::to_owned)
        .collect()
}

fn mentions_the_default_app(workflow: &Node) -> bool {
    workflow
        .scalars()
        .iter()
        .any(|text| text.contains("--app=velnor-release"))
}

type Holder = (String, String, String);

fn token_holders(workflow: &Node) -> Result<Vec<Holder>, Box<dyn Error>> {
    let mut holders = Vec::new();
    for (id, job) in jobs(workflow)? {
        for step in steps(job) {
            if let Some(value) = step.at(&["env", RECOVERY_TOKEN]) {
                holders.push((
                    id.to_owned(),
                    step.get("id")
                        .and_then(Node::text)
                        .unwrap_or_default()
                        .to_owned(),
                    value.text().unwrap_or_default().to_owned(),
                ));
            }
        }
    }
    Ok(holders)
}

fn position(job: &Node, matches: impl Fn(&Node) -> bool) -> Result<usize, Box<dyn Error>> {
    steps(job)
        .iter()
        .position(matches)
        .ok_or_else(|| "no such step".into())
}

#[test]
fn a_custom_app_slug_reaches_every_publishing_and_recovery_command() -> TestResult {
    let archive =
        format!("{CUSTOM}[[binaries]]\npackage = \"app\"\nplatforms = [\"linux-x64\"]\n");
    let (_, family) = generate(
        &pin()?,
        &tools_like(&format!(
            "{CUSTOM}family_trigger = \"tag_push\"\ncommit_file = true\n"
        )),
    )?;
    let released = [
        (tree(CUSTOM)?, "tag", "release record"),
        (tree(CUSTOM)?, "finalize", "release publish"),
        (tree(&archive)?, "publish-app", "release publish"),
        (family, "publish-family", "release publish"),
    ];
    let mut wrong = Vec::new();
    for (workflow, id, command) in &released {
        if app_arguments(job(workflow, id)?, command) != ["--app=jackin-release"] {
            wrong.push(*id);
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
    assert_eq!(
        app_arguments(job(&tree(CUSTOM)?, "tag")?, "release preflight"),
        ["--app=jackin-release"]
    );
    Ok(())
}

#[test]
fn the_recovery_token_is_held_by_the_record_step_of_a_custom_app_and_by_no_step_otherwise()
-> TestResult {
    assert_eq!(
        token_holders(&tree(CUSTOM)?)?,
        [(
            "tag".to_owned(),
            "record".to_owned(),
            "${{ steps.app.outputs.token }}".to_owned()
        )]
    );
    let default = tree("roots = [\".\"]\n")?;
    assert_eq!(
        app_arguments(job(&default, "tag")?, "release record"),
        ["--app=velnor-release"]
    );
    assert_eq!(token_holders(&default)?, Vec::<Holder>::new());
    Ok(())
}

#[test]
fn the_app_token_is_minted_before_the_record_step_and_revoked_after_it() -> TestResult {
    let workflow = tree(CUSTOM)?;
    let tag = job(&workflow, "tag")?;
    let mint = position(tag, |step| {
        step.get("id").and_then(Node::text) == Some("app")
    })?;
    let record = position(tag, |step| {
        step.get("id").and_then(Node::text) == Some("record")
    })?;
    let revoke = position(tag, |step| {
        step.get("run").and_then(Node::text) == Some("velnor-ci revoke-token")
    })?;
    assert!(mint < record && record < revoke, "{mint} {record} {revoke}");
    Ok(())
}

fn gated(patch: u64) -> Result<Option<GenerateError>, Box<dyn Error>> {
    let config = format!(
        "{CUSTOM}[[binaries]]\npackage = \"app\"\nplatforms = [\"linux-x64\"]\ntarget = \"gnu\"\n"
    );
    let mut view = release_view(&[APP], Some(&config))?;
    view.files.insert(
        LOCK_PATH,
        LOCK.replace("0.1.81", &format!("0.1.{patch}")).into_bytes(),
    );
    Ok(expected_files(&view).err())
}

#[test]
fn a_custom_app_slug_is_refused_below_the_helper_that_parses_it() -> TestResult {
    let refused = gated(124)?;
    assert!(
        matches!(
            refused,
            Some(GenerateError::ConfigKeyHelperTooOld {
                key: "release_app_slug",
                first: (0, 1, 125),
                ..
            })
        ),
        "{refused:?}"
    );
    let refused = gated(125)?;
    assert!(
        matches!(refused, Some(GenerateError::PreflightAppHelperTooOld(_))),
        "{refused:?}"
    );
    let accepted = gated(VERDICT_RECORD_HELPER.patch())?;
    assert!(accepted.is_none(), "{accepted:?}");
    Ok(())
}

#[test]
fn the_tag_rulesets_of_a_custom_app_are_left_to_the_repository() -> TestResult {
    let view = release_view(&[APP], Some(CUSTOM))?;
    let wanted = Some(GenerateError::RulesetNeedsDefaultApp {
        slug: "jackin-release".to_owned(),
    });
    assert_eq!(release_ruleset(&view).err(), wanted);
    assert_eq!(release_ruleset_drift(&view, "[]").err(), wanted);
    Ok(())
}

#[test]
fn recorded_sample_uses_custom_app_for_attested_tag_push() -> TestResult {
    let recorded = fs::read_to_string(
        samples().join("release-bin-app-slug/expected/.github/workflows/release.yml"),
    )?;
    let workflow = parse(&recorded)?;
    let publish = job(&workflow, "publish-family")?;
    assert_eq!(
        app_arguments(publish, "release publish"),
        ["--app=jackin-release"]
    );
    assert!(!mentions_the_default_app(&workflow));
    Ok(())
}
