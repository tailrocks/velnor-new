// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};
use velnor_model::PREVIEW_WORKFLOW_PATH;

use super::{FULL_CONDITION, TestResult, preview_tap_view, render_pair};
use crate::job_trust_boundary::{secret_job_violations, violations};
use crate::job_trust_boundary_helpers::command_layer_only;
use crate::release_fixture::APP;
use crate::step_refs::{Callees, dangling_refs};
use crate::yaml_tree::parse;

const GATE_EXPR: &str = "steps.status.outputs.state == 'published'";

fn step_named<'a>(steps: &'a [Value], name: &str) -> Result<&'a Value, String> {
    steps
        .iter()
        .find(|step| step["name"] == name)
        .ok_or_else(|| format!("missing step {name:?}"))
}

fn check_preflight_order(steps: &[Value], action_name: &str) -> TestResult {
    let gh_at = steps
        .iter()
        .position(|s| s["name"] == "Install gh@2.104.0")
        .ok_or("missing Install gh@2.104.0")?;
    let status_at = steps
        .iter()
        .position(|s| s["id"] == "status")
        .ok_or("missing status step")?;
    let guard_at = steps
        .iter()
        .position(|s| s["name"] == "Require a published or superseded preview")
        .ok_or("missing Require step")?;
    let action_at = steps
        .iter()
        .position(|s| s["name"] == action_name)
        .ok_or_else(|| format!("missing {action_name}"))?;
    assert!(gh_at < status_at && status_at < guard_at && guard_at < action_at);

    let status = &steps[status_at];
    assert_eq!(status["name"], "Read the preview release again");
    assert_eq!(status["env"]["GITHUB_TOKEN"], "${{ github.token }}");
    assert_eq!(
        status["run"],
        "velnor-ci release preview-status --repo=\"$REPOSITORY\" --commit=\"$COMMIT\" --archive=\"$PREVIEW_ARCHIVES\""
    );
    let guard = &steps[guard_at];
    assert!(guard["if"].is_null());
    assert!(guard["continue-on-error"].is_null());
    assert_eq!(guard["env"]["STATE"], "${{ steps.status.outputs.state }}");
    assert_eq!(
        guard["run"],
        "test \"$STATE\" = published -o \"$STATE\" = superseded"
    );

    for step in &steps[guard_at + 1..] {
        if step["run"] == "velnor-ci revoke-token" {
            continue;
        }
        let cond = step["if"].as_str().ok_or("missing gated step if")?;
        assert!(cond.contains(GATE_EXPR), "{step}: {cond}");
    }
    Ok(())
}

fn assert_notify_isolation(job: &Value, steps: &[Value]) -> TestResult {
    for (k, v) in [
        ("MISE_NO_CONFIG", "1"),
        ("MISE_NO_ENV", "1"),
        ("MISE_NO_HOOKS", "1"),
        ("MISE_AUTO_INSTALL", "0"),
    ] {
        assert_eq!(job["env"][k], v, "notify-tap env {k}");
    }
    let mise = step_named(steps, "Install mise")?;
    for flag in ["install", "cache", "env", "export_path", "add_shims_to_path"] {
        assert_eq!(mise["with"][flag], Value::Bool(false), "{flag}");
    }
    assert_eq!(mise["with"]["working_directory"], "${{ runner.temp }}");
    Ok(())
}

fn assert_token_confinement(notify_steps: &[Value], formulas: &[&str]) -> TestResult {
    let mut github_token_steps = Vec::new();
    let mut app_token_steps = Vec::new();
    for step in notify_steps {
        let serialized = step.to_string();
        if serialized.contains("github.token") {
            github_token_steps.push(step["name"].as_str().unwrap_or_default());
        }
        if serialized.contains("steps.app.outputs.token") {
            app_token_steps.push(step);
        }
    }
    assert_eq!(github_token_steps, ["Read the preview release again"]);
    assert_eq!(app_token_steps.len(), formulas.len() + 1);
    for step in &app_token_steps[..formulas.len()] {
        assert_eq!(step["env"]["GITHUB_TOKEN"], "${{ steps.app.outputs.token }}");
        let mut stripped = (*step).clone();
        assert!(!stripped["if"].to_string().contains("${{ steps.app.outputs.token }}"));
        stripped["env"]["GITHUB_TOKEN"] = Value::Null;
        stripped["if"] = Value::Null;
        assert!(!stripped.to_string().contains("steps.app.outputs.token"));
    }
    let revoke = notify_steps.last().ok_or("missing revoke step")?;
    assert_eq!(revoke["name"], "Revoke the release App token");
    assert_eq!(
        revoke["if"],
        "${{ always() && steps.app.outputs.token != '' }}"
    );
    assert_eq!(revoke["continue-on-error"], Value::Bool(true));
    assert_eq!(revoke["run"], "velnor-ci revoke-token");
    assert_eq!(
        revoke["env"]["VELNOR_APP_TOKEN"],
        "${{ steps.app.outputs.token }}"
    );
    Ok(())
}

pub(super) fn permissions_preflight_confinement_and_revoke() -> TestResult {
    let floor = format!("0.1.{}", velnor_model::helper_gates::PREVIEW_HELPER.patch());
    let toml = "family_tag = \"tools-v{{ version }}\"\nfamily_trigger = \"tag_push\"\nattest = true\n[[binaries]]\npackage = \"app\"\n[preview]\nkeep = 5\n[tap]\nrepo = \"acme/homebrew-tools\"\n";
    let view = preview_tap_view(&[APP], toml, &floor)?;
    let (preview_text, preview_doc, release_text, release_doc) = render_pair(&view)?;
    assert_eq!(preview_text.matches("velnor-ci revoke-token").count(), 1);
    assert_eq!(release_text.matches("velnor-ci revoke-token").count(), 2);
    assert!(preview_text.contains("# jactionlint ignore=concurrency-cancels-release"));

    let jobs = preview_doc["jobs"].as_object().ok_or("no jobs")?;
    let tree = parse(&preview_text)?;
    let order = tree.get("jobs").ok_or("no jobs")?.keys();
    assert!(
        order.ends_with(&["publish-preview", "prune-previews", "notify-tap"]),
        "{order:?}"
    );
    assert_eq!(
        jobs["publish-preview"]["outputs"],
        json!({ "release_state": "${{ steps.preview.outputs.state }}" })
    );
    assert_eq!(
        jobs["preview-version"]["outputs"],
        json!({
            "version": "${{ steps.version.outputs.version }}",
            "state": "${{ steps.status.outputs.state }}",
            "attempt": "${{ github.run_attempt }}",
        })
    );
    assert_eq!(
        jobs["prune-previews"]["permissions"],
        json!({ "contents": "write", "attestations": "read" })
    );
    assert_eq!(
        jobs["prune-previews"]["concurrency"],
        json!({
            "group": "preview-publish",
            "cancel-in-progress": false,
            "queue": "max",
        })
    );
    assert_eq!(
        jobs["notify-tap"]["permissions"],
        json!({ "contents": "read", "attestations": "read" })
    );
    assert_eq!(release_doc["jobs"]["notify-tap"]["permissions"], json!({}));

    assert!(jobs["prune-previews"]["environment"].is_null());
    assert_eq!(jobs["notify-tap"]["environment"], json!("release"));

    for id in ["prune-previews", "notify-tap"] {
        let job = &jobs[id];
        assert_eq!(job["needs"], json!(["preview-version", "publish-preview"]), "{id}");
        assert_eq!(job["if"], FULL_CONDITION, "{id}");
        assert_eq!(job["runs-on"], "ubuntu-26.04", "{id}");
        for step in job["steps"].as_array().ok_or("no steps")? {
            assert!(
                !step["uses"]
                    .as_str()
                    .is_some_and(|u| u.starts_with("actions/checkout@")),
                "{id} must not check out"
            );
        }
    }

    let prune_steps = jobs["prune-previews"]["steps"].as_array().ok_or("no prune steps")?;
    assert_notify_isolation(&jobs["prune-previews"], prune_steps)?;
    check_preflight_order(prune_steps, "Prune the old previews")?;
    let prune_cmd = step_named(prune_steps, "Prune the old previews")?;
    assert_eq!(prune_cmd["if"], "${{ steps.status.outputs.state == 'published' }}");
    assert_eq!(
        prune_cmd["run"],
        "velnor-ci release prune-previews --repo=\"$REPOSITORY\" --keep=5 --keep-tag=\"preview-$COMMIT\" --tap=acme/homebrew-tools"
    );

    let notify_steps = jobs["notify-tap"]["steps"].as_array().ok_or("no notify steps")?;
    assert_notify_isolation(&jobs["notify-tap"], notify_steps)?;
    check_preflight_order(notify_steps, "Create the tap dispatch App token")?;
    let app = step_named(notify_steps, "Create the tap dispatch App token")?;
    assert_eq!(app["if"], "${{ steps.status.outputs.state == 'published' }}");
    assert_eq!(
        app["run"],
        "velnor-ci app-token --owner=acme --repository=homebrew-tools --permission=actions:write"
    );
    assert_token_confinement(notify_steps, &["app-preview"])?;

    assert_eq!(violations(&preview_text)?, Vec::<String>::new());
    assert_eq!(secret_job_violations(&preview_text)?, Vec::<String>::new());
    let (checked, dangling) = dangling_refs(&preview_doc, &Callees::new());
    assert!(checked > 0, "{PREVIEW_WORKFLOW_PATH}: checked={checked}");
    assert_eq!(dangling, Vec::<String>::new());
    Ok(())
}

pub(super) fn assert_two_binary_and_custom_secrets(
    preview_text: &str,
    preview_doc: &Value,
    release_doc: &Value,
) -> TestResult {
    let notify = &preview_doc["jobs"]["notify-tap"];
    let steps = notify["steps"].as_array().ok_or("missing steps")?;
    let app = step_named(steps, "Create the tap dispatch App token")?;
    assert_eq!(
        app["env"]["VELNOR_APP_CLIENT_ID"],
        "${{ secrets.CUSTOM_TAP_ID }}"
    );
    assert_eq!(
        app["env"]["VELNOR_APP_PRIVATE_KEY"],
        "${{ secrets.CUSTOM_TAP_KEY }}"
    );
    for step in steps {
        if step["id"] != "app" {
            let text = step.to_string();
            assert!(!text.contains("CUSTOM_TAP_ID"));
            assert!(!text.contains("CUSTOM_TAP_KEY"));
        }
    }
    let dispatches: Vec<&Value> = steps
        .iter()
        .filter(|s| {
            s["run"]
                .as_str()
                .is_some_and(|r| r.contains("homebrew dispatch"))
        })
        .collect();
    assert_eq!(dispatches.len(), 2);
    for (step, formula) in dispatches.iter().zip(["app-preview", "tools-preview"]) {
        let cond = step["if"].as_str().ok_or("missing dispatch if")?;
        assert!(cond.contains("!cancelled()"), "{formula}: {cond}");
        assert!(!cond.contains("success()"), "{formula}: {cond}");
        assert_eq!(step["env"]["TAG"], "preview-${{ github.sha }}");
        assert_eq!(
            step["run"],
            format!("velnor-ci homebrew dispatch --tap=acme/homebrew-tools --formula={formula} --tag=\"$TAG\"")
        );
    }
    let release_dispatches: Vec<&str> = release_doc["jobs"]["notify-tap"]["steps"]
        .as_array()
        .ok_or("missing release steps")?
        .iter()
        .filter_map(|s| s["run"].as_str())
        .filter(|r| r.contains("homebrew dispatch"))
        .collect();
    assert_eq!(release_dispatches.len(), 2);
    assert!(release_dispatches[0].contains("--formula=app "));
    assert!(release_dispatches[1].contains("--formula=tools "));
    command_layer_only(|| -> TestResult {
        assert_eq!(violations(preview_text)?, Vec::<String>::new());
        assert_eq!(secret_job_violations(preview_text)?, Vec::<String>::new());
        Ok(())
    })
}
