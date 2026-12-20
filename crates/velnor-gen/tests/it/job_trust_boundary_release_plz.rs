// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;

use serde_json::Value;

use crate::facts::TestResult;
use crate::golden::samples;
use crate::job_trust_boundary::{secret_job_violations, violations};

const REFUSAL: &str = "velnor-ci release check-config release-plz.toml --tag-pattern release-plz.toml 'app-v{{ version }}' --tag-pattern release-plz.toml '{{ package }}-v{{ version }}' --repo=\"$REPOSITORY\" --manifests";
const TOKEN: &str = "${{ steps.app.outputs.token }}";
const TAG_SPELLINGS: [&str; 6] = [
    "\"$RUNNER_TEMP/release-plz\" release-pr --forge github --manifest-path Cargo.toml --config release-plz.toml",
    "RUST_LOG=debug \"$RUNNER_TEMP/release-plz\" release --config release-plz.toml",
    "env RUST_LOG=debug release-plz release --config release-plz.toml",
    "timeout 60 release-plz release --config release-plz.toml",
    "bash -c 'release-plz release --config release-plz.toml'",
    "true && release-plz release --config=release-plz.toml",
];
const MOVED_SPELLINGS: [&str; 3] = [
    "cd app\nrelease-plz release --config release-plz.toml",
    "cd app && release-plz release --config release-plz.toml",
    "pushd app\nrelease-plz release --config release-plz.toml",
];

fn job(steps: &[(&str, &str)]) -> String {
    let steps: Vec<serde_json::Value> = steps
        .iter()
        .map(|(name, run)| {
            let mut step = serde_json::json!({ "name": name, "run": run });
            if *name == "tag" {
                step["env"] = serde_json::json!({ "GITHUB_TOKEN": TOKEN });
            }
            step
        })
        .collect();
    serde_json::json!({ "jobs": { "j": { "steps": steps } } }).to_string()
}

fn flagged() -> Vec<String> {
    vec!["j: \"tag\" carries a token".to_owned()]
}

#[test]
fn release_plz_holding_a_token_without_the_config_refusal_before_it_is_a_violation() -> TestResult {
    for run in TAG_SPELLINGS {
        assert_eq!(violations(&job(&[("tag", run)]))?, flagged(), "{run}");
    }
    Ok(())
}

#[test]
fn a_config_refusal_after_release_plz_does_not_guard_it() -> TestResult {
    let workflow = job(&[("tag", TAG_SPELLINGS[0]), ("refuse", REFUSAL)]);
    assert_eq!(violations(&workflow)?, flagged());
    Ok(())
}

#[test]
fn only_the_generated_release_plz_command_is_guarded_by_the_refusal() -> TestResult {
    crate::job_trust_boundary_helpers::command_layer_only(|| -> TestResult {
        let workflow = job(&[("refuse", REFUSAL), ("tag", TAG_SPELLINGS[0])]);
        assert_eq!(violations(&workflow)?, Vec::<String>::new());
        for run in &TAG_SPELLINGS[1..] {
            let workflow = job(&[("refuse", REFUSAL), ("tag", run)]);
            assert_eq!(violations(&workflow)?, flagged(), "{run}");
        }
        Ok(())
    })
}

#[test]
fn an_extra_repository_command_is_not_hidden_by_a_valid_release_plz_refusal() -> TestResult {
    let run = "make test; release-plz release --config release-plz.toml";
    let workflow = job(&[("refuse", REFUSAL), ("tag", run)]);
    assert_eq!(violations(&workflow)?, flagged());
    Ok(())
}

#[test]
fn a_config_refusal_that_does_not_list_the_config_release_plz_reads_does_not_guard_it() -> TestResult
{
    let other = "velnor-ci release check-config other/release-plz.toml --repo=\"$REPOSITORY\"";
    let without_config = "release-plz release";
    for (refusal, run) in [
        (other, TAG_SPELLINGS[0]),
        (REFUSAL, without_config),
        (
            REFUSAL,
            "release-plz release --config tools/release-plz.toml",
        ),
    ] {
        let workflow = job(&[("refuse", refusal), ("tag", run)]);
        assert_eq!(violations(&workflow)?, flagged(), "{refusal} / {run}");
    }
    Ok(())
}

#[test]
fn release_plz_in_another_directory_is_not_guarded_by_a_refusal_of_the_root_config() -> TestResult {
    crate::job_trust_boundary_helpers::command_layer_only(|| -> TestResult {
        for run in MOVED_SPELLINGS {
            let workflow = job(&[("refuse", REFUSAL), ("tag", run)]);
            assert_eq!(violations(&workflow)?, flagged(), "{run}");
        }
        let moved_refusal = "cd tools\nvelnor-ci release check-config release-plz.toml";
        let workflow = job(&[("refuse", moved_refusal), ("tag", TAG_SPELLINGS[0])]);
        assert_eq!(violations(&workflow)?, flagged());
        let guarded = job(&[("refuse", REFUSAL), ("tag", TAG_SPELLINGS[0])]);
        assert_eq!(violations(&guarded)?, Vec::<String>::new());
        let directory = serde_json::json!({ "run": { "working-directory": "app" } });
        let mut by_step: Value = serde_json::from_str(&guarded)?;
        by_step["jobs"]["j"]["steps"][1]["working-directory"] = "app".into();
        let mut by_job: Value = serde_json::from_str(&guarded)?;
        by_job["jobs"]["j"]["defaults"] = directory.clone();
        let mut by_workflow: Value = serde_json::from_str(&guarded)?;
        by_workflow["defaults"] = directory;
        for workflow in [by_step, by_job, by_workflow] {
            assert_eq!(violations(&workflow.to_string())?, flagged(), "{workflow}");
        }
        Ok(())
    })
}

#[test]
fn an_unrecognized_config_refusal_cannot_make_a_token_job_safe() -> TestResult {
    let refusal = "velnor-ci release check-config release-plz.toml tools/release-plz.toml --repo=\"$REPOSITORY\"";
    let workflow = job(&[("refuse", refusal), ("tag", TAG_SPELLINGS[0])]);
    assert_eq!(violations(&workflow)?, flagged());
    Ok(())
}

#[test]
fn a_refusal_that_is_an_echo_argument_conditional_or_allowed_to_fail_does_not_guard_release_plz()
-> TestResult {
    crate::job_trust_boundary_helpers::command_layer_only(|| -> TestResult {
        let echoed = "echo velnor-ci release check-config release-plz.toml";
        let workflow = job(&[("refuse", echoed), ("tag", TAG_SPELLINGS[0])]);
        assert_eq!(violations(&workflow)?, flagged());
        for key in ["continue-on-error", "if"] {
            let mut guarded: Value =
                serde_json::from_str(&job(&[("refuse", REFUSAL), ("tag", TAG_SPELLINGS[0])]))?;
            guarded["jobs"]["j"]["steps"][0][key] = true.into();
            assert_eq!(violations(&guarded.to_string())?, flagged(), "{key}");
        }
        let mut required: Value =
            serde_json::from_str(&job(&[("refuse", REFUSAL), ("tag", TAG_SPELLINGS[0])]))?;
        required["jobs"]["j"]["steps"][0]["continue-on-error"] = false.into();
        assert_eq!(violations(&required.to_string())?, Vec::<String>::new());
        Ok(())
    })
}

#[test]
fn an_opaque_command_in_a_token_job_counts_as_release_plz() -> TestResult {
    let workflow = job(&[("tag", "\"$BIN\" release --config release-plz.toml")]);
    assert_eq!(violations(&workflow)?, flagged());
    Ok(())
}

#[test]
fn only_the_generated_release_plz_archive_unpack_is_safe() -> TestResult {
    crate::job_trust_boundary_helpers::command_layer_only(|| -> TestResult {
        let generated = "tar --extract --gzip --file \"$RUNNER_TEMP/release-plz.tar.gz\" --directory \"$RUNNER_TEMP\" release-plz";
        let changed = "tar --extract --file \"$RUNNER_TEMP/release-plz.tar.gz\" release-plz";
        assert_eq!(
            violations(&job(&[
                ("unpack", generated),
                ("tag", ". \"$VELNOR_EXEC\" plan")
            ]))?,
            Vec::<String>::new()
        );
        assert_eq!(
            violations(&job(&[
                ("unpack", changed),
                ("tag", ". \"$VELNOR_EXEC\" plan")
            ]))?,
            flagged()
        );
        Ok(())
    })
}

#[test]
fn a_generated_release_workflow_without_its_config_refusal_hands_the_app_token_to_release_plz()
-> TestResult {
    crate::job_trust_boundary_location::in_workflow("release-bin/release.yml", || -> TestResult {
        let path = samples().join("release-bin/expected/.github/workflows/release.yml");
        let original = fs::read_to_string(path)?;
        assert_eq!(violations(&original)?, Vec::<String>::new());
        for unguarded in [
            original.replace(
                "velnor-ci release check-config",
                "velnor-ci release preflight",
            ),
            original.replace(
                "velnor-ci release check-config release-plz.toml",
                "velnor-ci release check-config other.toml",
            ),
        ] {
            let found = violations(&unguarded)?;
            for step in [
                "release-pr: \"Open the release pull request of the repository root\" carries a token",
                "tag: \"Tag the releases of the repository root\" carries a token",
            ] {
                assert!(found.iter().any(|line| line == step), "{step}: {found:?}");
            }
        }
        Ok(())
    })
}

fn holding_the_release_key(steps: &[(&str, &str)]) -> Result<String, Box<dyn std::error::Error>> {
    let mut workflow: Value = serde_json::from_str(&job(steps))?;
    workflow["jobs"]["j"]["steps"][0]["env"] =
        serde_json::json!({ "VELNOR_APP_PRIVATE_KEY": "${{ secrets.DEPLOY_KEY }}" });
    Ok(workflow.to_string())
}

fn secret_flagged(step: &str) -> Vec<String> {
    vec![format!(
        "j: references a secret and runs repository code in \"{step}\""
    )]
}

#[test]
fn a_secret_job_whose_release_plz_follows_the_config_refusal_runs_no_repository_code() -> TestResult
{
    crate::job_trust_boundary_helpers::command_layer_only(|| -> TestResult {
        let workflow = holding_the_release_key(&[
            ("mint", ". \"$VELNOR_EXEC\" plan"),
            ("refuse", REFUSAL),
            ("tag", TAG_SPELLINGS[0]),
        ])?;
        assert_eq!(secret_job_violations(&workflow)?, Vec::<String>::new());
        Ok(())
    })
}

#[test]
fn a_secret_job_whose_release_plz_has_no_config_refusal_runs_repository_code() -> TestResult {
    crate::job_trust_boundary_helpers::command_layer_only(|| -> TestResult {
        let workflow = holding_the_release_key(&[
            ("mint", ". \"$VELNOR_EXEC\" plan"),
            ("tag", TAG_SPELLINGS[0]),
        ])?;
        assert_eq!(secret_job_violations(&workflow)?, secret_flagged("tag"));
        Ok(())
    })
}

#[test]
fn a_cargo_step_after_the_guarded_release_plz_of_a_secret_job_is_repository_code() -> TestResult {
    crate::job_trust_boundary_helpers::command_layer_only(|| -> TestResult {
        let workflow = holding_the_release_key(&[
            ("mint", ". \"$VELNOR_EXEC\" plan"),
            ("refuse", REFUSAL),
            ("tag", TAG_SPELLINGS[0]),
            ("build", "cargo build"),
        ])?;
        assert_eq!(secret_job_violations(&workflow)?, secret_flagged("build"));
        Ok(())
    })
}
