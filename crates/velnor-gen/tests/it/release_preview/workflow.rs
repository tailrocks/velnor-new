// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value;
use velnor_gen::{GenerateError, expected_files};
use velnor_model::{
    CommitSha, HelperRelease, HelperVersion, Os, PREVIEW_WORKFLOW_PATH, Platform, RepoPath,
    RunnerLabel, SelfHostedPools, Sha256,
};
use velnor_release::{ReleaseFiles, ReleasePlan};
use velnor_render::render_release_with_mise;
use velnor_rust::{CONFIG_PATH, LOCK_PATH};
use velnor_test_support::gh_expr::{Value as ExprValue, evaluate};

use super::{BASE_TOML, TestResult, pin_helper, preview_files, read_text, view_with};
use crate::job_trust_boundary::{secret_job_violations, violations};
use crate::job_trust_boundary_helpers::{
    command_layer_only, field_references_secret, token_reference,
};
use crate::private_sources_handoff::HANDOFF_SECTION;
use crate::release_fixture::APP;
use crate::step_refs::{Callees, dangling_refs};
use crate::yaml_tree::{Node, document};

const ISOLATED_ENV: [(&str, &str); 4] = [
    ("MISE_NO_CONFIG", "1"),
    ("MISE_NO_ENV", "1"),
    ("MISE_NO_HOOKS", "1"),
    ("MISE_AUTO_INSTALL", "0"),
];
const PRODUCER: &str = "private-sources";
const SCRIPT: &str = "ci/native-libs.sh";

fn with_rust_ci(toml: &str, extra_ci: &str) -> Result<velnor_model::RepoView, Box<dyn std::error::Error>> {
    let mut view = view_with(&[APP], toml)?;
    view.files.insert(
        CONFIG_PATH,
        format!("full_run = \"off\"\n{extra_ci}").into_bytes(),
    );
    Ok(view)
}

fn eval_job_if(cond: &str, git_ref: &str, state: &str) -> bool {
    let value = evaluate(cond, &|name| match name {
        "github.ref" => Ok(ExprValue::Str(git_ref.to_owned())),
        "github.event.repository.default_branch" => Ok(ExprValue::Str("main".to_owned())),
        "needs.preview-version.outputs.state" => Ok(ExprValue::Str(state.to_owned())),
        other => Err(format!("unexpected variable {other}")),
    })
    .unwrap_or_else(|e| unreachable!("bad if `{cond}`: {e}"));
    value == ExprValue::Bool(true)
}

fn assert_job_policies(jobs: &serde_json::Map<String, Value>) {
    for (id, job) in jobs {
        assert!(job["environment"].is_null(), "{id} has environment");
        assert!(!job["permissions"].is_null(), "{id} omits permissions");
        let cond = job["if"].as_str().unwrap_or_default();
        assert!(
            !cond.contains("always()") && !cond.contains("failure()"),
            "{id}: {cond}"
        );
        if id == "preview-version" {
            assert!(eval_job_if(cond, "refs/heads/main", ""), "{id}");
            assert!(!eval_job_if(cond, "refs/heads/other", ""), "{id}");
        } else if id == "prune-previews" {
            assert!(
                !cond.contains("needs.preview-version.outputs.state == 'open'"),
                "{id}: {cond}"
            );
            assert!(cond.contains("!cancelled()"), "{id}: {cond}");
            assert!(
                cond.contains("needs.publish-preview.outputs.release_state == 'open'"),
                "{id}: {cond}"
            );
        } else {
            assert!(eval_job_if(cond, "refs/heads/main", "open"), "{id}");
            for (r, s) in [
                ("refs/heads/other", "open"),
                ("refs/heads/main", "published"),
                ("refs/heads/main", "superseded"),
                ("refs/heads/main", ""),
            ] {
                assert!(!eval_job_if(cond, r, s), "{id} ({r}, {s})");
            }
        }
        assert_eq!(
            job["permissions"]["contents"] == "write",
            id == "publish-preview" || id == "prune-previews",
            "{id}"
        );
        let is_sums = id == "sums-preview";
        assert_eq!(job["permissions"]["id-token"] == "write", is_sums, "{id}");
        assert_eq!(job["permissions"]["attestations"] == "write", is_sums, "{id}");
        assert_eq!(
            job["permissions"]["attestations"] == "read",
            id == "preview-version" || id == "publish-preview" || id == "prune-previews",
            "{id}"
        );
        for step in job["steps"].as_array().into_iter().flatten() {
            if let Some(run) = step["run"].as_str() {
                assert!(!run.contains("${{"), "{id}: {run}");
            }
            if id == "publish-preview" || id == "prune-previews" {
                assert!(
                    !step["uses"]
                        .as_str()
                        .is_some_and(|u| u.starts_with("actions/checkout@")),
                    "{id} must not check out"
                );
            }
        }
    }
}

#[test]
fn triggers_permissions_tokens_conditions_and_job_order() -> TestResult {
    let mut view = view_with(&[APP], BASE_TOML)?;
    view.files
        .insert(CONFIG_PATH, b"full_run = \"off\"\ndefault_branch = \"trunk\"\n".to_vec());
    let (text, json, tree) = preview_files(&view)?;
    assert_eq!(json["on"]["push"]["branches"], serde_json::json!(["trunk"]));
    assert_eq!(json["on"]["workflow_dispatch"], serde_json::json!({}));
    assert_eq!(tree.get("permissions"), Some(&Node::Map(Vec::new())));
    let job_ids: Vec<&str> = tree.get("jobs").ok_or("no jobs")?.keys();
    assert_eq!(
        job_ids,
        [
            "preview-version",
            "build-app-linux-x64",
            "build-app-linux-arm64",
            "build-app-macos-arm64",
            "sums-preview",
            "publish-preview",
            "prune-previews",
        ]
    );
    assert!(!jobs_map_has_notify(&tree));
    assert_eq!(
        tree.at(&["jobs", "sums-preview", "needs"]).ok_or("no sums needs")?.texts(),
        [
            "build-app-linux-x64",
            "build-app-linux-arm64",
            "build-app-macos-arm64",
            "preview-version",
        ]
    );
    assert_eq!(
        tree.at(&["jobs", "publish-preview", "needs"])
            .ok_or("no publish needs")?
            .texts(),
        ["sums-preview", "preview-version"]
    );
    assert_eq!(
        tree.at(&["jobs", "prune-previews", "needs"])
            .ok_or("no prune needs")?
            .texts(),
        ["preview-version", "publish-preview"]
    );
    let jobs = json["jobs"].as_object().ok_or("no jobs object")?;
    assert_job_policies(jobs);
    let (checked, dangling) = dangling_refs(&json, &Callees::new());
    assert!(checked > 0);
    assert_eq!(dangling, Vec::<String>::new());
    for (job_id, prefix) in [
        ("preview-version", "velnor-ci release preview-status "),
        ("publish-preview", "velnor-ci release preview-tag "),
        ("prune-previews", "velnor-ci release preview-status "),
        ("prune-previews", "velnor-ci release prune-previews "),
    ] {
        let steps = jobs[job_id]["steps"].as_array().ok_or("no steps")?;
        let gh_pos = steps
            .iter()
            .position(|step| step["name"] == "Install gh@2.104.0")
            .ok_or("missing Install gh")?;
        let cmd_pos = steps
            .iter()
            .position(|step| step["run"].as_str().is_some_and(|run| run.starts_with(prefix)))
            .ok_or("missing preview command")?;
        assert!(gh_pos < cmd_pos, "{job_id}: gh install must precede command");
    }
    let mut token_steps = Vec::new();
    for (id, job) in jobs {
        for step in job["steps"].as_array().into_iter().flatten() {
            if step.to_string().contains("github.token") {
                token_steps.push((id.as_str(), step["name"].as_str().unwrap_or_default()));
            }
        }
    }
    assert_eq!(
        token_steps,
        [
            ("preview-version", "Read the preview release"),
            ("prune-previews", "Read the preview release again"),
            ("prune-previews", "Prune the old previews"),
            ("publish-preview", "Open the preview release"),
            ("publish-preview", "Publish the preview release"),
        ]
    );
    assert_eq!(violations(&text)?, Vec::<String>::new());
    assert_eq!(secret_job_violations(&text)?, Vec::<String>::new());
    Ok(())
}

#[test]
fn private_sources_handoff_isolation_and_build_setup() -> TestResult {
    let bare_toml = "family_tag = \"tools-v{{ version }}\"\nattest = true\n[[binaries]]\npackage = \"app\"\ntarget = \"gnu\"\nplatforms = [\"linux-x64\", \"linux-arm64\"]\n[preview]\n";
    let mut bare_view = with_rust_ci(bare_toml, HANDOFF_SECTION)?;
    pin_helper(&mut bare_view, &format!("0.1.{}", velnor_gen::PREVIEW_HELPER.2));
    let (bare_text, _, _) = preview_files(&bare_view)?;
    let toml = format!(
        "family_tag = \"tools-v{{{{ version }}}}\"\nattest = true\n[[binaries]]\npackage = \"app\"\ntarget = \"gnu\"\nplatforms = [\"linux-x64\", \"linux-arm64\"]\nbuild_setup = \"{SCRIPT}\"\n[preview]\n"
    );
    let mut view = with_rust_ci(&toml, HANDOFF_SECTION)?;
    view.tracked_paths.insert(RepoPath::new(SCRIPT)?);
    pin_helper(&mut view, &format!("0.1.{}", velnor_gen::PREVIEW_HELPER.2));
    let (text, json, _) = preview_files(&view)?;
    let jobs = json["jobs"].as_object().ok_or("no jobs")?;
    assert!(jobs.contains_key(PRODUCER));
    assert_eq!(jobs[PRODUCER]["environment"]["name"], "private-sources");
    assert!(jobs[PRODUCER].to_string().contains("secrets.DEPS_APP_PRIVATE_KEY"));
    for (id, job) in jobs {
        if id != PRODUCER {
            assert!(!job.to_string().contains("secrets."), "{id} leaks secrets");
        }
        if id == "preview-version" || id == "prune-previews" || id.starts_with("build-") {
            for (k, v) in ISOLATED_ENV {
                assert_eq!(job["env"][k], v, "{id} env {k}");
            }
            for step in job["steps"].as_array().into_iter().flatten() {
                if step["uses"]
                    .as_str()
                    .is_some_and(|u| u.starts_with("jdx/mise-action@"))
                {
                    for flag in ["install", "cache", "env", "export_path", "add_shims_to_path"] {
                        assert_eq!(step["with"][flag], Value::Bool(false), "{id}: {flag}");
                    }
                    assert_eq!(step["with"]["working_directory"], "${{ runner.temp }}", "{id}");
                }
            }
        }
    }
    let producer_steps = &jobs[PRODUCER]["steps"].as_array().ok_or("no producer steps")?;
    assert_eq!(
        producer_steps[0]["name"],
        "Check the attempt (rerun all jobs if this fails)"
    );
    assert_eq!(
        producer_steps[0]["env"]["EXPECTED_ATTEMPT"],
        "${{ needs.preview-version.outputs.attempt }}"
    );
    assert_eq!(
        producer_steps[0]["run"],
        "test \"$GITHUB_RUN_ATTEMPT\" = \"$EXPECTED_ATTEMPT\""
    );
    assert!(
        producer_steps[1]["uses"]
            .as_str()
            .is_some_and(|u| u.starts_with("actions/checkout@"))
    );
    let build = &jobs["build-app-linux-x64"]["steps"].as_array().ok_or("no steps")?;
    let open = build
        .iter()
        .position(|s| s["run"].as_str().is_some_and(|r| r.contains("sources open")))
        .ok_or("missing sources open")?;
    let setup = build
        .iter()
        .position(|s| s["name"] == "Install build dependencies")
        .ok_or("missing build_setup")?;
    let cargo = build
        .iter()
        .position(|s| s["run"].as_str().is_some_and(|r| r.contains("-- cargo build")))
        .ok_or("missing cargo build")?;
    assert!(open < setup && setup < cargo);
    assert!(
        build[cargo]["run"]
            .as_str()
            .is_some_and(|r| r.contains(" --offline "))
    );
    assert_handoff_trust_boundary(&text, &json, &bare_text)
}

fn assert_handoff_trust_boundary(text: &str, json: &Value, bare_text: &str) -> TestResult {
    command_layer_only(|| -> TestResult {
        let unisolated: Vec<String> = violations(text)?
            .into_iter()
            .filter(|line| {
                !(line.starts_with("private-sources:")
                    || (line.starts_with("build-app-")
                        && line.contains(
                            "\"Open the sealed private sources of this job\" carries a token",
                        )))
            })
            .collect();
        assert_eq!(unisolated, Vec::<String>::new());
        let secret_unisolated: Vec<String> = secret_job_violations(text)?
            .into_iter()
            .filter(|line| !line.starts_with("private-sources:"))
            .collect();
        assert_eq!(secret_unisolated, Vec::<String>::new());
        assert_eq!(violations(text)?, violations(bare_text)?);
        assert_eq!(secret_job_violations(text)?, secret_job_violations(bare_text)?);
        Ok(())
    })?;
    let jobs = json["jobs"].as_object().ok_or("no jobs")?;
    for (id, job) in jobs {
        if !id.starts_with("build-") {
            continue;
        }
        let steps = job["steps"].as_array().ok_or("no steps")?;
        let open = steps
            .iter()
            .position(|step| step["run"].as_str().is_some_and(|run| run.contains("sources open")))
            .ok_or("missing sources open")?;
        for step in &steps[open + 1..] {
            assert!(
                !token_reference(step) && !field_references_secret(step),
                "{id}: post-open step carries credential: {step}"
            );
        }
    }
    Ok(())
}

#[test]
fn self_hosted_pools_move_eligible_preview_jobs_and_refuse_only_mode() -> TestResult {
    let toml = "family_tag = \"tools-v{{ version }}\"\nattest = true\n[[binaries]]\npackage = \"app\"\nplatforms = [\"linux-x64\"]\n[preview]\n";
    let only_view = with_rust_ci(
        toml,
        "runner = 'ubuntu-26.04-scale-set'\nos = 'linux'\nself_hosted_only = true\n",
    )?;
    assert!(matches!(
        expected_files(&only_view),
        Err(GenerateError::HostedRunnerRefused {
            workflow,
            job,
            label,
        }) if workflow == PREVIEW_WORKFLOW_PATH && job == "sums-preview" && label == "ubuntu-26.04"
    ));
    let view = with_rust_ci(toml, "")?;
    let lock = String::from_utf8(view.files.get(&LOCK_PATH).cloned().unwrap_or_default())?;
    let ver = lock
        .lines()
        .find_map(|line| line.strip_prefix("version = "))
        .ok_or("no helper version")?
        .trim_matches('"');
    let helper = HelperRelease::new(
        HelperVersion::new(ver)?,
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
    let builds = RunnerLabel::from_static("ubuntu-26.04-scale-set");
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
    )
    .map_err(GenerateError::Rules)?;
    let preview = rendered
        .get(&PREVIEW_WORKFLOW_PATH)
        .ok_or("no preview.yml")?;
    let json = document(preview)?;
    let jobs = json["jobs"].as_object().ok_or("no jobs")?;
    assert_eq!(jobs["preview-version"]["runs-on"], "ubuntu-26.04-scale-set");
    assert_eq!(jobs["build-app-linux-x64"]["runs-on"], "ubuntu-26.04-scale-set");
    assert_eq!(jobs["sums-preview"]["runs-on"], "ubuntu-26.04");
    assert_eq!(
        jobs["publish-preview"]["runs-on"],
        "ubuntu-26.04-scale-set-publish"
    );
    assert_eq!(
        jobs["prune-previews"]["runs-on"],
        "ubuntu-26.04-scale-set-publish"
    );
    Ok(())
}

fn jobs_map_has_notify(tree: &Node) -> bool {
    tree.get("jobs")
        .is_some_and(|jobs| jobs.keys().contains(&"notify-tap"))
}
