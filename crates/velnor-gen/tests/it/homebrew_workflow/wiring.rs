// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};
use velnor_test_support::gh_expr::{Value as ExprValue, evaluate};

use super::checks::{ENABLE_CMD, STATE_CMD, TestResult, steps_of};

const CANDIDATE_DIR_ENV: &str = "\"$RUNNER_TEMP/velnor-homebrew-candidate\"";
const CANDIDATE_DIR_WITH: &str = "${{ runner.temp }}/velnor-homebrew-candidate";

fn eval_text(expr: &str, vars: &[(&str, &str)]) -> Result<ExprValue, Box<dyn std::error::Error>> {
    evaluate(expr, &|name| {
        vars.iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| ExprValue::Str((*value).to_owned()))
            .ok_or_else(|| format!("unexpected expression symbol {name}"))
    })
    .map_err(Into::into)
}

pub(super) fn eval_bool(
    expr: &str,
    vars: &[(&str, &str)],
) -> Result<bool, Box<dyn std::error::Error>> {
    Ok(eval_text(expr, vars)?.truthy())
}

pub(super) fn assert_concurrency_and_expressions(doc: &Value) -> TestResult {
    let wf_group = "${{ inputs.formula && format('update-formula-formula-{0}', inputs.formula) || inputs.cask && format('update-formula-cask-{0}', inputs.cask) || 'update-formula-batch' }}";
    assert_eq!(
        doc["concurrency"],
        json!({ "group": wf_group, "cancel-in-progress": false, "queue": "max" })
    );
    assert_eq!(
        eval_text(
            wf_group,
            &[("inputs.formula", "widget"), ("inputs.cask", "")]
        )?,
        ExprValue::Str("update-formula-formula-widget".to_owned())
    );
    assert_eq!(
        eval_text(
            wf_group,
            &[("inputs.formula", ""), ("inputs.cask", "widget-cask")]
        )?,
        ExprValue::Str("update-formula-cask-widget-cask".to_owned())
    );
    assert_eq!(
        eval_text(wf_group, &[("inputs.formula", ""), ("inputs.cask", "")])?,
        ExprValue::Str("update-formula-batch".to_owned())
    );
    let update = &doc["jobs"]["update"];
    assert!(update.get("concurrency").is_none());
    let update_if = update["if"].as_str().ok_or("update has no if")?;
    assert_eq!(
        update_if,
        "${{ github.ref == format('refs/heads/{0}', github.event.repository.default_branch) }}"
    );
    assert!(eval_bool(
        update_if,
        &[
            ("github.ref", "refs/heads/main"),
            ("github.event.repository.default_branch", "main"),
        ]
    )?);
    assert!(!eval_bool(
        update_if,
        &[
            ("github.ref", "refs/heads/feature"),
            ("github.event.repository.default_branch", "main"),
        ]
    )?);
    let propose = &doc["jobs"]["propose"];
    assert_eq!(propose["needs"], json!(["update"]));
    assert_eq!(
        propose["concurrency"],
        json!({ "group": "update-formula-propose", "cancel-in-progress": false, "queue": "max" })
    );
    let propose_if = propose["if"].as_str().ok_or("propose has no if")?;
    assert_eq!(
        propose_if,
        "${{ needs.update.outputs.any_changed == 'true' }}"
    );
    assert!(eval_bool(
        propose_if,
        &[("needs.update.outputs.any_changed", "true")]
    )?);
    assert!(!eval_bool(
        propose_if,
        &[("needs.update.outputs.any_changed", "false")]
    )?);
    Ok(())
}

pub(super) fn assert_artifact_handoff_and_steps(doc: &Value) -> TestResult {
    let update = &doc["jobs"]["update"];
    assert_eq!(update["runs-on"], "ubuntu-26.04");
    assert_eq!(update["timeout-minutes"], 30);
    assert_eq!(
        update["outputs"],
        json!({
            "any_changed": "${{ steps.update-cask.outputs.any_changed || steps.update.outputs.any_changed }}",
            "artifact_id": "${{ steps.upload.outputs.artifact-id }}",
        })
    );
    let update_steps = steps_of(doc, "update")?;
    let gh_sha = update_steps[2]["with"]["sha256"]
        .as_str()
        .ok_or("missing sha256")?;
    assert!(!gh_sha.contains("${{") && gh_sha.len() == 64);
    assert_eq!(update_steps[2]["with"]["cache"], json!(false));
    assert_eq!(
        update_steps[3]["with"],
        json!({ "ref": "${{ github.sha }}", "fetch-depth": 1, "persist-credentials": false })
    );
    assert_eq!(
        update_steps[4]["if"],
        json!("${{ inputs.formula != '' && inputs.cask != '' }}")
    );
    assert_eq!(update_steps[5]["id"], "update");
    assert_eq!(update_steps[5]["if"], json!("${{ inputs.cask == '' }}"));
    assert_eq!(
        update_steps[5]["env"],
        json!({
            "GITHUB_TOKEN": "${{ github.token }}",
            "VELNOR_GH_VERSION": "2.104.0",
            "FORMULA": "${{ inputs.formula }}",
            "TAG": "${{ inputs.tag }}",
        })
    );
    assert_eq!(update_steps[6]["id"], "update-cask");
    assert_eq!(
        update_steps[6]["if"],
        json!("${{ inputs.formula == '' && inputs.cask != '' }}")
    );
    assert!(
        update_steps[5]["run"]
            .as_str()
            .is_some_and(|r| r.contains(CANDIDATE_DIR_ENV))
    );
    assert!(
        update_steps[6]["run"]
            .as_str()
            .is_some_and(|r| r.contains(CANDIDATE_DIR_ENV))
    );
    assert_eq!(update_steps[7]["id"], "upload");
    let upload_if = update_steps[7]["if"].as_str().ok_or("upload has no if")?;
    assert_eq!(
        upload_if,
        "${{ steps.update.outputs.any_changed == 'true' || steps.update-cask.outputs.any_changed == 'true' }}"
    );
    assert!(eval_bool(
        upload_if,
        &[
            ("steps.update.outputs.any_changed", "true"),
            ("steps.update-cask.outputs.any_changed", ""),
        ]
    )?);
    assert!(eval_bool(
        upload_if,
        &[
            ("steps.update.outputs.any_changed", ""),
            ("steps.update-cask.outputs.any_changed", "true"),
        ]
    )?);
    assert!(!eval_bool(
        upload_if,
        &[
            ("steps.update.outputs.any_changed", "false"),
            ("steps.update-cask.outputs.any_changed", ""),
        ]
    )?);
    assert_eq!(
        update_steps[7]["with"],
        json!({
            "name": "formulas",
            "path": CANDIDATE_DIR_WITH,
            "if-no-files-found": "error",
            "retention-days": 2,
        })
    );
    assert_eq!(update_steps[8]["if"], upload_if);
    assert_eq!(
        update_steps[8]["env"],
        json!({ "ARTIFACT_ID": "${{ steps.upload.outputs.artifact-id }}" })
    );
    assert_propose_steps(doc)
}

fn assert_propose_steps(doc: &Value) -> TestResult {
    let propose = &doc["jobs"]["propose"];
    assert_eq!(propose["runs-on"], "ubuntu-26.04");
    assert_eq!(propose["timeout-minutes"], 15);
    let steps = steps_of(doc, "propose")?;
    assert_eq!(
        steps[1]["with"],
        json!({ "ref": "${{ github.sha }}", "fetch-depth": 0, "persist-credentials": false })
    );
    assert_eq!(
        steps[2]["with"],
        json!({
            "artifact-ids": "${{ needs.update.outputs.artifact_id }}",
            "path": CANDIDATE_DIR_WITH,
            "digest-mismatch": "error",
        })
    );
    assert_eq!(steps[3]["id"], "app");
    assert_eq!(
        steps[3]["env"],
        json!({
            "VELNOR_APP_CLIENT_ID": "${{ secrets.TAP_BOT_APP_ID }}",
            "VELNOR_APP_PRIVATE_KEY": "${{ secrets.TAP_BOT_APP_PRIVATE_KEY }}",
            "VELNOR_API_URL": "${{ github.api_url }}",
            "OWNER": "${{ github.repository_owner }}",
            "REPO": "${{ github.event.repository.name }}",
        })
    );
    let propose_if = steps[4]["if"].as_str().ok_or("propose step has no if")?;
    assert_eq!(propose_if, "${{ steps.app.outputs.token != '' }}");
    assert!(eval_bool(
        propose_if,
        &[("steps.app.outputs.token", "tok")]
    )?);
    assert!(!eval_bool(propose_if, &[("steps.app.outputs.token", "")])?);
    assert_eq!(
        steps[4]["env"],
        json!({ "GITHUB_TOKEN": "${{ steps.app.outputs.token }}" })
    );
    assert!(
        steps[4]["run"]
            .as_str()
            .is_some_and(|r| r.contains(CANDIDATE_DIR_ENV))
    );
    let revoke_if = steps[5]["if"].as_str().ok_or("revoke has no if")?;
    assert_eq!(
        revoke_if,
        "${{ always() && steps.app.outputs.token != '' }}"
    );
    assert!(eval_bool(revoke_if, &[("steps.app.outputs.token", "tok")])?);
    assert!(!eval_bool(revoke_if, &[("steps.app.outputs.token", "")])?);
    assert_eq!(steps[5]["continue-on-error"], json!(true));
    assert_eq!(
        steps[5]["env"],
        json!({
            "VELNOR_APP_TOKEN": "${{ steps.app.outputs.token }}",
            "VELNOR_API_URL": "${{ github.api_url }}",
        })
    );
    Ok(())
}

pub(super) fn assert_keep_alive(doc: &Value) -> TestResult {
    let job = &doc["jobs"]["keep-alive"];
    assert!(job.get("needs").is_none());
    assert!(job.get("environment").is_none());
    assert!(job.get("concurrency").is_none());
    assert_eq!(job["runs-on"], "ubuntu-26.04");
    assert_eq!(job["timeout-minutes"], 5);
    assert_eq!(job["permissions"], json!({ "actions": "write" }));
    let job_if = job["if"].as_str().ok_or("keep-alive has no if")?;
    assert_eq!(job_if, "${{ github.event_name == 'schedule' }}");
    assert!(eval_bool(job_if, &[("github.event_name", "schedule")])?);
    for other in ["workflow_dispatch", "push", "pull_request"] {
        assert!(
            !eval_bool(job_if, &[("github.event_name", other)])?,
            "{other}"
        );
    }
    let steps = steps_of(doc, "keep-alive")?;
    assert_eq!(steps.len(), 2);
    for step in steps {
        assert!(
            !step["uses"]
                .as_str()
                .is_some_and(|u| u.starts_with("actions/checkout")),
            "keep-alive must not check out"
        );
    }
    assert_eq!(steps[0]["id"], "state");
    assert_eq!(steps[0]["name"], "Read the workflow state");
    assert!(steps[0].get("if").is_none());
    assert_eq!(
        steps[0]["env"],
        json!({ "GH_TOKEN": "${{ github.token }}" })
    );
    assert_eq!(steps[0]["run"], STATE_CMD);
    assert_eq!(steps[1]["name"], "Keep the schedule alive");
    assert_eq!(
        steps[1]["env"],
        json!({ "GH_TOKEN": "${{ github.token }}" })
    );
    assert_eq!(steps[1]["run"], ENABLE_CMD);
    let enable_if = steps[1]["if"].as_str().ok_or("enable step has no if")?;
    assert_eq!(
        enable_if,
        "${{ steps.state.outputs.state == 'active' || steps.state.outputs.state == 'disabled_inactivity' }}"
    );
    for state in ["active", "disabled_inactivity"] {
        assert!(
            eval_bool(enable_if, &[("steps.state.outputs.state", state)])?,
            "{state}"
        );
    }
    for state in ["disabled_manually", "disabled_fork", ""] {
        assert!(
            !eval_bool(enable_if, &[("steps.state.outputs.state", state)])?,
            "{state}"
        );
    }
    Ok(())
}
