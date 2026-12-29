// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::process::Command;

use serde_json::json;
use velnor_gen::{GenerateError, expected_files};
use velnor_model::{
    CommitSha, HelperRelease, HelperVersion, LintSyntax, Os, PREVIEW_WORKFLOW_PATH, Platform,
    RELEASE_WORKFLOW_PATH, RepoPath, RunnerLabel, SelfHostedPools, Sha256,
};
use velnor_release::{ReleaseFiles, ReleasePlan};
use velnor_render::{MAX_RUN_CHARACTERS, render_release_with_mise};
use velnor_test_support::gh_expr::{Value as ExprValue, evaluate};

use super::{TestResult, many_formula_view, preview_tap_view, render_pair};
use crate::job_trust_boundary::{secret_job_violations, violations};
use crate::job_trust_boundary_helpers::command_layer_only;
use crate::release_fixture::APP;
use crate::yaml_tree::document;

fn eval_job_if(
    expr: &str,
    git_ref: &str,
    pv_result: &str,
    pv_state: &str,
    pub_result: &str,
    pub_state: Option<&str>,
) -> Result<bool, String> {
    let val = evaluate(expr, &|name| match name {
        "github.ref" => Ok(ExprValue::Str(git_ref.to_owned())),
        "github.event.repository.default_branch" => Ok(ExprValue::Str("main".to_owned())),
        "needs.preview-version.result" => Ok(ExprValue::Str(pv_result.to_owned())),
        "needs.preview-version.outputs.state" => Ok(ExprValue::Str(pv_state.to_owned())),
        "needs.publish-preview.result" => Ok(ExprValue::Str(pub_result.to_owned())),
        "needs.publish-preview.outputs.release_state" => match pub_state {
            Some(s) => Ok(ExprValue::Str(s.to_owned())),
            None => Ok(ExprValue::Null),
        },
        other => Err(format!("unexpected variable {other}")),
    })?;
    Ok(val.truthy())
}

fn eval_step_status(expr: &str, status_state: &str, app_outcome: &str, token: &str) -> Result<bool, String> {
    let val = evaluate(expr, &|name| match name {
        "steps.status.outputs.state" => Ok(ExprValue::Str(status_state.to_owned())),
        "steps.app.outcome" => Ok(ExprValue::Str(app_outcome.to_owned())),
        "steps.app.outputs.token" => Ok(ExprValue::Str(token.to_owned())),
        other => Err(format!("unexpected variable {other}")),
    })?;
    Ok(val.truthy())
}

pub(super) fn preview_published_condition_and_failed_job_replay() -> TestResult {
    let floor = format!("0.1.{}", velnor_model::helper_gates::PREVIEW_HELPER.patch());
    let view = preview_tap_view(
        &[APP],
        "family_tag = \"tools-v{{ version }}\"\nfamily_trigger = \"tag_push\"\nattest = true\n[[binaries]]\npackage = \"app\"\n[preview]\n[tap]\nrepo = \"acme/homebrew-tools\"\n",
        &floor,
    )?;
    let (_, doc, _, _) = render_pair(&view)?;
    let prune_if = doc["jobs"]["prune-previews"]["if"]
        .as_str()
        .ok_or("missing prune if")?;
    let notify_if = doc["jobs"]["notify-tap"]["if"]
        .as_str()
        .ok_or("missing notify if")?;
    assert_eq!(prune_if, notify_if);
    for needed in [
        "!cancelled()",
        "needs.preview-version.result == 'success'",
        "needs.publish-preview.result == 'success'",
    ] {
        assert!(notify_if.contains(needed), "{notify_if}");
    }

    let cases = [
        ("refs/heads/main", "success", "open", "success", Some("open"), true),
        ("refs/heads/main", "success", "published", "skipped", None, true),
        ("refs/heads/main", "success", "open", "success", Some("published"), true),
        ("refs/heads/main", "success", "superseded", "skipped", None, false),
        ("refs/heads/main", "success", "open", "success", Some("superseded"), false),
        ("refs/heads/main", "success", "open", "failure", Some("open"), false),
        ("refs/heads/main", "success", "open", "skipped", Some(""), false),
        ("refs/heads/main", "failure", "published", "skipped", None, false),
        ("refs/heads/other", "success", "published", "skipped", None, false),
    ];
    for (git_ref, pv_res, pv_state, pub_res, pub_state, want) in cases {
        assert_eq!(
            eval_job_if(notify_if, git_ref, pv_res, pv_state, pub_res, pub_state)?,
            want,
            "{git_ref} {pv_res} {pv_state} {pub_res} {pub_state:?}"
        );
    }

    let guard_run = doc["jobs"]["prune-previews"]["steps"]
        .as_array()
        .ok_or("no prune steps")?
        .iter()
        .find(|s| s["name"] == "Require a published or superseded preview")
        .and_then(|s| s["run"].as_str())
        .ok_or("no guard run")?;
    for (state, exit_ok) in [
        ("published", true),
        ("superseded", true),
        ("open", false),
        ("", false),
        ("unexpected", false),
    ] {
        let status = Command::new("/bin/bash")
            .args(["-c", guard_run])
            .env("STATE", state)
            .status()?;
        assert_eq!(status.success(), exit_ok, "STATE={state}");
    }

    let prune_if_step = doc["jobs"]["prune-previews"]["steps"]
        .as_array()
        .ok_or("no prune steps")?
        .last()
        .and_then(|s| s["if"].as_str())
        .ok_or("no prune step if")?;
    let notify_steps = doc["jobs"]["notify-tap"]["steps"]
        .as_array()
        .ok_or("no notify steps")?;
    let app_if = notify_steps
        .iter()
        .find(|s| s["id"] == "app")
        .and_then(|s| s["if"].as_str())
        .ok_or("no app if")?;
    let dispatch_if = notify_steps
        .iter()
        .find(|s| {
            s["run"]
                .as_str()
                .is_some_and(|r| r.contains("homebrew dispatch"))
        })
        .and_then(|s| s["if"].as_str())
        .ok_or("no dispatch if")?;

    for (re_read, want) in [("superseded", false), ("open", false), ("published", true)] {
        assert_eq!(eval_step_status(prune_if_step, re_read, "success", "tok")?, want);
        assert_eq!(eval_step_status(app_if, re_read, "success", "tok")?, want);
        assert_eq!(eval_step_status(dispatch_if, re_read, "success", "tok")?, want);
    }
    Ok(())
}

pub(super) fn timeouts_and_28_name_64_char_boundary() -> TestResult {
    let floor = format!("0.1.{}", velnor_model::helper_gates::PREVIEW_HELPER.patch());
    let two_view = many_formula_view(2, "app", "a", true, &floor)?;
    let (_, two_doc, _, _) = render_pair(&two_view)?;
    assert_eq!(two_doc["jobs"]["notify-tap"]["timeout-minutes"], json!(12));

    let fifty = many_formula_view(50, "app", "a", true, &floor)?;
    let (_, fifty_doc, _, _) = render_pair(&fifty)?;
    assert_eq!(fifty_doc["jobs"]["notify-tap"]["timeout-minutes"], json!(60));

    let prefix_54 = "a".repeat(54);
    let view_28 = many_formula_view(28, &prefix_54, "asset", true, &floor)?;
    let without_28 = many_formula_view(28, &prefix_54, "asset", false, &floor)?;
    let mut files_with = expected_files(&view_28)?;
    let files_without = expected_files(&without_28)?;
    assert_eq!(
        files_with.get(&RELEASE_WORKFLOW_PATH),
        files_without.get(&RELEASE_WORKFLOW_PATH)
    );
    let preview_text = files_with
        .remove(&PREVIEW_WORKFLOW_PATH)
        .ok_or("missing preview.yml")?;
    let doc_28 = document(&preview_text)?;
    let jobs = doc_28["jobs"].as_object().ok_or("missing jobs")?;
    for (id, job) in jobs {
        for step in job["steps"].as_array().into_iter().flatten() {
            if let Some(run) = step["run"].as_str() {
                assert!(
                    run.chars().count() <= MAX_RUN_CHARACTERS,
                    "{id}: run too long: {run}"
                );
            }
        }
    }
    let notify_steps = jobs["notify-tap"]["steps"].as_array().ok_or("no notify")?;
    let dispatches: Vec<&str> = notify_steps
        .iter()
        .filter_map(|s| s["run"].as_str())
        .filter(|r| r.contains("homebrew dispatch"))
        .collect();
    assert_eq!(dispatches.len(), 28);
    for (i, run) in dispatches.iter().enumerate() {
        let formula = format!("{prefix_54}{i:02}-preview");
        assert_eq!(formula.len(), 64);
        assert!(run.contains(&format!("--formula={formula} ")), "{run}");
    }
    let prune_run = jobs["prune-previews"]["steps"]
        .as_array()
        .and_then(|steps| steps.last())
        .and_then(|step| step["run"].as_str())
        .ok_or("missing prune run")?;
    assert!(prune_run.contains("--tap=acme/homebrew-tools"));
    assert!(!prune_run.contains("--formula"));
    Ok(())
}

fn read_text(view: &velnor_model::RepoView, path: &str) -> Result<String, Box<dyn std::error::Error>> {
    let bytes = view
        .files
        .get(&RepoPath::new(path)?)
        .ok_or_else(|| format!("missing {path}"))?;
    Ok(String::from_utf8(bytes.clone())?)
}

pub(super) fn self_hosted_pools_route_preview_post_publish_jobs_to_credentials()
-> TestResult {
    let floor = format!("0.1.{}", velnor_model::helper_gates::PREVIEW_HELPER.patch());
    let toml = "family_tag = \"tools-v{{ version }}\"\nfamily_trigger = \"tag_push\"\nattest = true\n[[binaries]]\npackage = \"app\"\nplatforms = [\"linux-x64\"]\n[preview]\n[tap]\nrepo = \"acme/homebrew-tools\"\n";
    let view = preview_tap_view(&[APP], toml, &floor)?;
    let helper = HelperRelease::new(
        HelperVersion::new(floor)?,
        CommitSha::new("a".repeat(40))?,
        Platform::ALL
            .into_iter()
            .map(|p| Ok((p, Sha256::new("a".repeat(64))?)))
            .collect::<Result<_, Box<dyn std::error::Error>>>()?,
    )?;
    let files = ReleaseFiles {
        runners: velnor_rust::release_runners_for(&helper),
        release_toml: Some(toml.to_owned()),
        release_plz_toml: [(".".to_owned(), read_text(&view, "release-plz.toml")?)].into(),
        mise_tomls: vec![read_text(&view, "mise.toml")?],
        mise_lock: read_text(&view, "mise.lock")?,
        ..ReleaseFiles::default()
    };
    let plan = ReleasePlan::read(&files)?;
    let tools = plan.build_tools(&velnor_rust::tool_pins(&view.files)?, &files.mise_lock)?;
    let builds = RunnerLabel::from_static("velnor-box");
    let credentials = RunnerLabel::from_static("ubuntu-26.04-scale-set-publish");
    let pools = SelfHostedPools {
        builds: &builds,
        credentials: &credentials,
        builds_os: Some(Os::Linux),
    };
    let rendered = render_release_with_mise(
        &plan,
        &helper,
        "main",
        None,
        (None, Some(pools)),
        tools.as_ref(),
        LintSyntax::Jactionlint,
    )
    .map_err(GenerateError::Rules)?;
    let preview = rendered
        .get(&PREVIEW_WORKFLOW_PATH)
        .ok_or("no preview.yml")?;
    let json = document(preview)?;
    let jobs = json["jobs"].as_object().ok_or("no jobs")?;
    assert_eq!(jobs["preview-version"]["runs-on"], "velnor-box");
    assert_eq!(jobs["build-app-linux-x64"]["runs-on"], "velnor-box");
    assert_eq!(
        jobs["publish-preview"]["runs-on"],
        "ubuntu-26.04-scale-set-publish"
    );
    assert_eq!(
        jobs["prune-previews"]["runs-on"],
        "ubuntu-26.04-scale-set-publish"
    );
    assert_eq!(
        jobs["notify-tap"]["runs-on"],
        "ubuntu-26.04-scale-set-publish"
    );
    assert!(jobs["prune-previews"]["environment"].is_null());
    assert_eq!(jobs["notify-tap"]["environment"], "release");
    command_layer_only(|| -> TestResult {
        assert_eq!(violations(preview)?, Vec::<String>::new());
        assert_eq!(secret_job_violations(preview)?, Vec::<String>::new());
        Ok(())
    })
}
