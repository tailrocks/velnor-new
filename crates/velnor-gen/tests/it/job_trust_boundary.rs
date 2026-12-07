// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;

use serde_json::Value;

use crate::facts::TestResult;
use crate::golden::{sample_dirs, samples};
use crate::release_plz_run::{refused_configs, release_plz_configs};

const SECRET_MARKERS: &[&str] = &[
    "GITHUB_TOKEN",
    "GH_TOKEN",
    "github.token",
    "ACTIONS_RUNTIME_TOKEN",
    "secrets.",
];
const PROVENANCE_SCOPES: &[&str] = &["id-token", "attestations"];
const PROVENANCE_VIOLATION: &str =
    "runs repository code in a job that holds id-token or attestations write";
const VERDICT_MARKERS: &[&str] = &[
    "velnor-ci verify",
    "velnor-ci gate",
    "velnor-ci cache check",
    "cache verify",
    "$VELNOR_EXEC\" gate ",
    "$VELNOR_EXEC\" cache check ",
];

fn text(value: &Value) -> String {
    value.to_string()
}

fn holds_the_signing_key(job: &Value) -> bool {
    text(job).contains("secrets.sources_signing_key")
}

fn fetches_without_a_token(step: &Value) -> bool {
    step["run"]
        .as_str()
        .is_some_and(|run| run.contains("$VELNOR_EXEC\" fetch "))
        && !step["if"]
            .as_str()
            .is_some_and(|condition| condition.contains(".outputs.token != ''"))
}

fn runs_repository_code(step: &Value) -> bool {
    let run = step["run"].as_str().unwrap_or_default();
    run.contains("$VELNOR_EXEC\" run ")
        || run.contains("cargo")
        || run.contains("mise run")
        || step["uses"].as_str().is_some_and(|u| u.starts_with("./"))
}

fn holds_provenance_write(job: &Value) -> bool {
    PROVENANCE_SCOPES
        .iter()
        .any(|scope| job["permissions"][scope] == "write")
}

fn in_another_directory(step: &Value, job: &Value, workflow: &Value) -> bool {
    !step["working-directory"].is_null()
        || !job["defaults"]["run"]["working-directory"].is_null()
        || !workflow["defaults"]["run"]["working-directory"].is_null()
}

fn runs_unrefused_release_plz(step: &Value, refused: &[(String, Value)], moved: bool) -> bool {
    release_plz_configs(step["run"].as_str().unwrap_or_default())
        .iter()
        .any(|config| {
            moved
                || config.as_ref().is_none_or(|path| {
                    !refused.iter().any(|(refused_path, condition)| {
                        refused_path == path && (condition.is_null() || *condition == step["if"])
                    })
                })
        })
}

fn needs_a_clean_job(step: &Value, inherited: &str) -> Option<&'static str> {
    let own = text(step);
    if SECRET_MARKERS
        .iter()
        .any(|m| own.contains(m) || inherited.contains(m))
    {
        return Some("carries a token");
    }
    let run = step["run"].as_str().unwrap_or_default();
    if VERDICT_MARKERS.iter().any(|m| run.contains(m)) {
        return Some("produces a verdict");
    }
    None
}

pub(crate) fn violations(workflow: &str) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let parsed: Value = crate::yaml_tree::document(workflow)?;
    let mut found = Vec::new();
    let workflow_env = text(&parsed["env"]);
    for (id, job) in parsed["jobs"].as_object().ok_or("jobs")? {
        let inherited = format!("{workflow_env}{}", text(&job["env"]));
        let provenance = holds_provenance_write(job);
        let signing = holds_the_signing_key(job);
        let mut executed = false;
        let mut refused: Vec<(String, Value)> = Vec::new();
        for step in job["steps"].as_array().map_or(&[][..], Vec::as_slice) {
            let moved = in_another_directory(step, job, &parsed);
            let runs_code = runs_repository_code(step)
                || runs_unrefused_release_plz(step, &refused, moved)
                || (signing && fetches_without_a_token(step));
            if (executed || runs_code)
                && let Some(why) = needs_a_clean_job(step, &inherited)
            {
                found.push(format!("{id}: {} {why}", step["name"]));
            }
            if provenance && runs_code {
                found.push(format!("{id}: {} {PROVENANCE_VIOLATION}", step["name"]));
            }
            executed |= runs_code;
            if !moved && step["continue-on-error"].is_null() {
                let condition = step["if"].clone();
                refused.extend(
                    refused_configs(step["run"].as_str().unwrap_or_default())
                        .into_iter()
                        .map(|path| (path, condition.clone())),
                );
            }
        }
    }
    Ok(found)
}

#[test]
fn no_token_or_verdict_step_follows_repository_code_in_the_same_job() -> TestResult {
    let mut all = Vec::new();
    for dir in sample_dirs(&samples())? {
        let workflows = dir.join("expected/.github/workflows");
        let Ok(entries) = fs::read_dir(&workflows) else {
            continue;
        };
        for entry in entries {
            let path = entry?.path();
            for found in violations(&fs::read_to_string(&path)?)? {
                all.push(format!("{}: {found}", path.display()));
            }
        }
    }
    assert!(all.is_empty(), "{}", all.join("\n"));
    Ok(())
}

#[test]
fn a_token_step_after_a_cargo_step_is_a_violation() -> TestResult {
    let workflow = "jobs:\n  j:\n    steps:\n      - name: build\n        run: cargo build\n      - name: publish\n        env:\n          GITHUB_TOKEN: ${{ github.token }}\n        run: echo\n";
    assert_eq!(
        violations(workflow)?,
        vec!["j: \"publish\" carries a token".to_owned()]
    );
    Ok(())
}

#[test]
fn a_step_that_runs_repository_code_and_carries_a_token_is_a_violation() -> TestResult {
    let workflow = "jobs:\n  j:\n    steps:\n      - name: build\n        env:\n          GITHUB_TOKEN: ${{ github.token }}\n        run: cargo build\n";
    assert_eq!(
        violations(workflow)?,
        vec!["j: \"build\" carries a token".to_owned()]
    );
    Ok(())
}

#[test]
fn a_token_in_the_workflow_or_job_environment_reaches_every_step() -> TestResult {
    let steps =
        "      - name: build\n        run: cargo build\n      - name: after\n        run: echo\n";
    let expected = vec![
        "j: \"build\" carries a token".to_owned(),
        "j: \"after\" carries a token".to_owned(),
    ];
    let workflow_level =
        format!("env:\n  GH_TOKEN: ${{{{ github.token }}}}\njobs:\n  j:\n    steps:\n{steps}");
    let job_level = format!(
        "jobs:\n  j:\n    env:\n      GITHUB_TOKEN: ${{{{ github.token }}}}\n    steps:\n{steps}"
    );
    assert_eq!(violations(&workflow_level)?, expected);
    assert_eq!(violations(&job_level)?, expected);
    Ok(())
}

#[test]
fn the_generated_gate_and_cache_check_commands_are_verdicts() -> TestResult {
    let workflow = "jobs:\n  j:\n    steps:\n      - name: build\n        run: cargo build\n      - name: gate\n        run: '. \"$VELNOR_EXEC\" gate --spec-env GATE_SPEC'\n      - name: check\n        run: '. \"$VELNOR_EXEC\" cache check --success \"$CACHE_OK\"'\n";
    assert_eq!(
        violations(workflow)?,
        vec![
            "j: \"gate\" produces a verdict".to_owned(),
            "j: \"check\" produces a verdict".to_owned()
        ]
    );
    Ok(())
}

#[test]
fn a_verdict_step_injected_after_the_tests_of_a_generated_workflow_is_a_violation() -> TestResult {
    let path = samples().join("two-roots/expected/.github/workflows/ci.yml");
    let marker = "      - name: Upload cache metrics\n";
    let injected = fs::read_to_string(path)?.replacen(
        marker,
        &format!("      - name: Verify\n        run: '. \"$VELNOR_EXEC\" cache verify'\n{marker}"),
        1,
    );
    assert_eq!(
        violations(&injected)?,
        vec!["rust-root: \"Verify\" produces a verdict".to_owned()]
    );
    Ok(())
}

#[test]
fn a_job_that_holds_provenance_write_and_runs_repository_code_is_a_violation() -> TestResult {
    for scope in PROVENANCE_SCOPES {
        let workflow = format!(
            "jobs:\n  j:\n    permissions:\n      {scope}: write\n    steps:\n      - name: build\n        run: cargo build\n      - name: after\n        run: echo\n"
        );
        assert_eq!(
            violations(&workflow)?,
            vec![format!("j: \"build\" {PROVENANCE_VIOLATION}")]
        );
    }
    let read_only = "jobs:\n  j:\n    permissions:\n      id-token: read\n      contents: read\n    steps:\n      - name: build\n        run: cargo build\n";
    assert_eq!(violations(read_only)?, Vec::<String>::new());
    Ok(())
}

#[test]
fn a_build_step_injected_into_a_generated_attest_job_is_a_violation() -> TestResult {
    let path = samples().join("release-bin-attest/expected/.github/workflows/release.yml");
    let marker = "      - name: Write SHA256SUMS\n";
    let injected = fs::read_to_string(path)?.replacen(
        marker,
        &format!("      - name: Build\n        run: cargo build\n{marker}"),
        1,
    );
    assert_eq!(
        violations(&injected)?,
        vec![format!("sums-app: \"Build\" {PROVENANCE_VIOLATION}")]
    );
    Ok(())
}

const REFUSAL: &str = "velnor-ci release check-config release-plz.toml --repo=\"$REPOSITORY\"";
const TOKEN: &str = "${{ steps.app.outputs.token }}";
const TAG_SPELLINGS: [&str; 6] = [
    "\"$RUNNER_TEMP/release-plz\" release --config release-plz.toml",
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
fn release_plz_after_the_config_refusal_is_not_repository_code_in_any_spelling() -> TestResult {
    for run in TAG_SPELLINGS {
        let workflow = job(&[("refuse", REFUSAL), ("tag", run)]);
        assert_eq!(violations(&workflow)?, Vec::<String>::new(), "{run}");
    }
    Ok(())
}

#[test]
fn a_config_refusal_that_does_not_list_the_config_release_plz_reads_does_not_guard_it() -> TestResult {
    let other = "velnor-ci release check-config other/release-plz.toml --repo=\"$REPOSITORY\"";
    let without_config = "release-plz release";
    for (refusal, run) in [
        (other, TAG_SPELLINGS[0]),
        (REFUSAL, without_config),
        (REFUSAL, "release-plz release --config tools/release-plz.toml"),
    ] {
        let workflow = job(&[("refuse", refusal), ("tag", run)]);
        assert_eq!(violations(&workflow)?, flagged(), "{refusal} / {run}");
    }
    Ok(())
}

#[test]
fn release_plz_in_another_directory_is_not_guarded_by_a_refusal_of_the_root_config() -> TestResult {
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
}

#[test]
fn a_config_refusal_listing_several_files_guards_each_config_it_lists() -> TestResult {
    let refusal = "velnor-ci release check-config release-plz.toml tools/release-plz.toml --repo=\"$REPOSITORY\"";
    let run = "release-plz release --config tools/release-plz.toml";
    let workflow = job(&[("refuse", refusal), ("tag", run)]);
    assert_eq!(violations(&workflow)?, Vec::<String>::new());
    Ok(())
}

#[test]
fn a_refusal_that_is_an_echo_argument_conditional_or_allowed_to_fail_does_not_guard_release_plz()
-> TestResult {
    let echoed = "echo velnor-ci release check-config release-plz.toml";
    let workflow = job(&[("refuse", echoed), ("tag", TAG_SPELLINGS[0])]);
    assert_eq!(violations(&workflow)?, flagged());
    for key in ["continue-on-error", "if"] {
        let mut guarded: Value = serde_json::from_str(&job(&[("refuse", REFUSAL), ("tag", TAG_SPELLINGS[0])]))?;
        guarded["jobs"]["j"]["steps"][0][key] = true.into();
        assert_eq!(violations(&guarded.to_string())?, flagged(), "{key}");
    }
    Ok(())
}

#[test]
fn an_opaque_command_in_a_token_job_counts_as_release_plz() -> TestResult {
    let workflow = job(&[("tag", "\"$BIN\" release --config release-plz.toml")]);
    assert_eq!(violations(&workflow)?, flagged());
    Ok(())
}

#[test]
fn unpacking_the_release_plz_archive_is_not_a_release_plz_run() -> TestResult {
    let unpack = "tar --extract --file \"$RUNNER_TEMP/release-plz.tar.gz\" release-plz";
    assert_eq!(
        violations(&job(&[("unpack", unpack), ("tag", "echo")]))?,
        Vec::<String>::new()
    );
    Ok(())
}

#[test]
fn a_generated_release_workflow_without_its_config_refusal_hands_the_app_token_to_release_plz()
-> TestResult {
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
}

fn sealing_job(fetch_if: Option<&str>) -> String {
    let mut fetch = serde_json::json!({
        "name": "fetch",
        "run": ". \"$VELNOR_EXEC\" fetch --manifest-path Cargo.toml",
    });
    if let Some(condition) = fetch_if {
        fetch["if"] = serde_json::json!(condition);
    }
    let seal = serde_json::json!({
        "name": "seal",
        "env": { "VELNOR_SOURCES_SIGNING_KEY": "${{ secrets.sources_signing_key }}" },
        "run": ". \"$VELNOR_EXEC\" sources seal",
    });
    serde_json::json!({ "jobs": { "j": { "steps": [fetch, seal] } } }).to_string()
}

#[test]
fn a_fetch_without_a_token_gate_in_the_job_that_holds_the_signing_key_is_repository_code()
-> TestResult {
    assert_eq!(
        violations(&sealing_job(None))?,
        vec!["j: \"seal\" carries a token".to_owned()]
    );
    Ok(())
}

#[test]
fn a_fetch_gated_on_its_own_token_is_not_repository_code() -> TestResult {
    let gated = sealing_job(Some("${{ steps.private-token-a.outputs.token != '' }}"));
    assert_eq!(violations(&gated)?, Vec::<String>::new());
    Ok(())
}
