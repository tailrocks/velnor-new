// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;

use serde_json::{Value, json};

use crate::facts::TestResult;
use crate::golden::samples;
use crate::job_trust_boundary::{secret_job_violations, violations};

const TOKEN: &str = "${{ github.token }}";
const EXPECTED_TOKEN: &str = "j: \"build\" carries a token";

fn workflow(step: Value) -> String {
    workflow_with_steps(vec![step])
}

fn workflow_with_steps(steps: Vec<Value>) -> String {
    let mut job = serde_json::Map::new();
    job.insert("steps".to_owned(), Value::Array(steps));
    json!({"jobs": {"j": Value::Object(job)}}).to_string()
}

#[test]
fn shell_executors_are_repository_code_and_only_report_a_boundary_violation_with_a_token()
-> TestResult {
    crate::job_trust_boundary_helpers::command_layer_only(|| -> TestResult {
        let commands = [
            ("make", "make test"),
            ("scripts path", "./scripts/check.sh"),
            ("bash script", "bash scripts/check.sh"),
            ("npm", "npm test"),
            ("just", "just check"),
            ("python", "python scripts/check.py"),
        ];
        for (name, command) in commands {
            let step = json!({"name": "build", "run": command});
            let guarded = workflow_with_steps(vec![
                step,
                json!({"name": "publish", "env": {"GITHUB_TOKEN": TOKEN}}),
            ]);
            assert_eq!(
                violations(&guarded)?,
                vec!["j: \"publish\" carries a token".to_owned()],
                "{name}"
            );
            let safe = workflow_with_steps(vec![
                json!({"name": "helper", "run": ". \"$VELNOR_EXEC\" plan"}),
                json!({"name": "publish", "env": {"GITHUB_TOKEN": TOKEN}}),
            ]);
            assert_eq!(violations(&safe)?, Vec::<String>::new(), "{name}");
        }
        Ok(())
    })
}

#[test]
fn helper_allowlist_accepts_only_enumerated_single_helper_invocations() -> TestResult {
    crate::job_trust_boundary_helpers::command_layer_only(|| -> TestResult {
        for run in [
            ". \"$VELNOR_EXEC\" plan --full",
            ". \"$VELNOR_EXEC\" inputs save --target-dir target",
            "velnor-ci release check-config release-plz.toml --tag-pattern release-plz.toml '{{ package }}-v{{ version }}' --branch-prefix release-plz.toml release-plz- --repo=\"$REPOSITORY\" --manifests",
        ] {
            let guarded = workflow_with_steps(vec![
                json!({"name": "helper", "run": run}),
                json!({"name": "publish", "env": {"GITHUB_TOKEN": TOKEN}}),
            ]);
            assert_eq!(violations(&guarded)?, Vec::<String>::new(), "{run}");
        }
        for run in [
            ". \"$VELNOR_EXEC\" unlisted-command",
            ". \"$VELNOR_EXEC\" plan --arbitrary-arg",
            ". \"$VELNOR_EXEC\" plan; make test",
            ". \"$VELNOR_EXEC\" plan\necho unsafe",
            ". \"$VELNOR_EXEC\" run -- cargo build",
            "PATH=/tmp velnor-ci release check-config release-plz.toml",
        ] {
            let guarded = workflow_with_steps(vec![
                json!({"name": "helper", "run": run}),
                json!({"name": "publish", "env": {"GITHUB_TOKEN": TOKEN}}),
            ]);
            assert_eq!(
                violations(&guarded)?,
                vec!["j: \"publish\" carries a token".to_owned()],
                "{run}"
            );
        }
        Ok(())
    })
}

#[test]
fn helper_installer_evaluation_is_safe_only_for_the_exact_renderer_payload() -> TestResult {
    crate::job_trust_boundary_helpers::command_layer_only(|| -> TestResult {
        let path = samples().join("image-private-handoff/expected/.github/workflows/ci.yml");
        let workflow = crate::yaml_tree::document(&fs::read_to_string(path)?)?;
        let steps: Vec<Value> = workflow["jobs"]
            .as_object()
            .ok_or("jobs")?
            .values()
            .flat_map(|job| job["steps"].as_array().into_iter().flatten())
            .filter(|step| {
                matches!(
                    step["run"].as_str(),
                    Some(
                        "eval \"$VELNOR_HELPER_INSTALL_TOOLS\""
                            | "eval \"$VELNOR_HELPER_INSTALL_LAUNCHER\""
                    )
                )
            })
            .cloned()
            .collect();
        for (run, variable) in [
            (
                "eval \"$VELNOR_HELPER_INSTALL_TOOLS\"",
                "VELNOR_HELPER_INSTALL_TOOLS",
            ),
            (
                "eval \"$VELNOR_HELPER_INSTALL_LAUNCHER\"",
                "VELNOR_HELPER_INSTALL_LAUNCHER",
            ),
        ] {
            let mut step = steps
                .iter()
                .find(|step| step["run"] == run)
                .cloned()
                .ok_or("installer step")?;
            let safe = workflow_with_steps(vec![
                step.clone(),
                json!({"name": "publish", "env": {"GITHUB_TOKEN": TOKEN}}),
            ]);
            assert_eq!(violations(&safe)?, Vec::<String>::new(), "{run}");
            step["env"][variable] = "make test".into();
            let changed = workflow_with_steps(vec![
                step,
                json!({"name": "publish", "env": {"GITHUB_TOKEN": TOKEN}}),
            ]);
            assert_eq!(
                violations(&changed)?,
                vec!["j: \"publish\" carries a token".to_owned()],
                "{run}"
            );
        }
        Ok(())
    })
}

#[test]
fn release_checksum_generation_accepts_only_the_renderer_command_shape() -> TestResult {
    crate::job_trust_boundary_helpers::command_layer_only(|| -> TestResult {
        let path = samples().join("release-bin-attest/expected/.github/workflows/release.yml");
        let workflow = crate::yaml_tree::document(&fs::read_to_string(path)?)?;
        let mut step = workflow["jobs"]
            .as_object()
            .ok_or("jobs")?
            .values()
            .flat_map(|job| job["steps"].as_array().into_iter().flatten())
            .find(|step| {
                step["name"] == "Write SHA256SUMS"
                    && step["run"]
                        .as_str()
                        .is_some_and(|run| run.starts_with("sha256sum "))
            })
            .cloned()
            .ok_or("checksum step")?;
        let run = step["run"].as_str().ok_or("run")?.to_owned();
        let safe = workflow_with_steps(vec![
            step.clone(),
            json!({"name": "publish", "env": {"GITHUB_TOKEN": TOKEN}}),
        ]);
        assert_eq!(violations(&safe)?, Vec::<String>::new());
        for unsafe_run in [
            format!("PATH=/tmp {run}"),
            run.replacen(" > SHA256SUMS", "; make test > SHA256SUMS", 1),
        ] {
            step["run"] = unsafe_run.into();
            let changed = workflow_with_steps(vec![
                step.clone(),
                json!({"name": "publish", "env": {"GITHUB_TOKEN": TOKEN}}),
            ]);
            assert_eq!(
                violations(&changed)?,
                vec!["j: \"publish\" carries a token".to_owned()]
            );
        }
        Ok(())
    })
}

#[test]
fn release_plz_preparation_scripts_are_safe_only_at_the_renderer_shape() -> TestResult {
    let path = samples().join("release-bin/expected/.github/workflows/release.yml");
    let original = fs::read_to_string(path)?;
    let mut workflow = crate::yaml_tree::document(&original)?;
    let steps = workflow["jobs"]["release-pr"]["steps"]
        .as_array_mut()
        .ok_or("release-pr steps")?;
    let download = steps
        .iter_mut()
        .find(|step| step["name"] == "Download release-plz")
        .ok_or("release-plz download")?;
    let run = download["run"]
        .as_str()
        .ok_or("release-plz download run")?
        .to_owned();
    download["run"] = format!("{run}; make test").into();
    let found = violations(&workflow.to_string())?;
    assert!(
        found.iter().any(|violation| {
            violation == "release-pr: \"Create the release App token\" carries a token"
        }),
        "{found:?}"
    );
    Ok(())
}

#[test]
fn restore_all_helper_accepts_only_the_renderer_root_target_pairs() -> TestResult {
    crate::job_trust_boundary_helpers::command_layer_only(|| -> TestResult {
        let allowed = ". \"$VELNOR_EXEC\" inputs restore-all --root-target \"${GITHUB_WORKSPACE}\"/. \"${GITHUB_WORKSPACE}\"/target --scope-cache \"${RUNNER_TEMP}/velnor-input-scopes-${GITHUB_JOB}.json\"";
        let safe = workflow_with_steps(vec![
            json!({"name": "helper", "run": allowed}),
            json!({"name": "publish", "env": {"GITHUB_TOKEN": TOKEN}}),
        ]);
        assert_eq!(violations(&safe)?, Vec::<String>::new());
        for run in [
            format!("{allowed} --unknown value"),
            ". \"$VELNOR_EXEC\" inputs restore-all --root-target root target extra --scope-cache scope"
                .to_owned(),
        ] {
            let unsafe_workflow = workflow_with_steps(vec![
                json!({"name": "helper", "run": run}),
                json!({"name": "publish", "env": {"GITHUB_TOKEN": TOKEN}}),
            ]);
            assert_eq!(
                violations(&unsafe_workflow)?,
                vec!["j: \"publish\" carries a token".to_owned()],
                "{run}"
            );
        }
        Ok(())
    })
}

#[test]
fn docker_builds_with_a_local_context_are_repository_code() -> TestResult {
    let local = json!({
        "name": "build",
        "uses": "docker/build-push-action@sha",
        "with": {"context": "."},
        "env": {"GITHUB_TOKEN": TOKEN}
    });
    let remote = json!({
        "name": "build",
        "uses": "docker/build-push-action@sha",
        "with": {"context": "https://github.com/acme/project.git"},
        "env": {"GITHUB_TOKEN": TOKEN}
    });
    assert_eq!(
        violations(&workflow(local))?,
        vec![EXPECTED_TOKEN.to_owned()]
    );
    assert_eq!(
        violations(&workflow(remote))?,
        vec![EXPECTED_TOKEN.to_owned()]
    );
    Ok(())
}

#[test]
fn local_actions_are_repository_code_but_external_actions_are_not() -> TestResult {
    crate::job_trust_boundary_helpers::command_layer_only(|| -> TestResult {
        let local =
            json!({"name": "build", "uses": "./.github/actions/build", "env": {"GITHUB_TOKEN": TOKEN}});
        let external =
            json!({"name": "build", "uses": "actions/setup-node@sha", "env": {"GITHUB_TOKEN": TOKEN}});
        assert_eq!(
            violations(&workflow(local))?,
            vec![EXPECTED_TOKEN.to_owned()]
        );
        assert_eq!(violations(&workflow(external))?, Vec::<String>::new());
        Ok(())
    })
}

#[test]
fn reusable_workflows_with_inherited_secrets_are_repository_code() -> TestResult {
    let inherited = json!({
        "jobs": {"j": {
            "uses": "acme/project/.github/workflows/check.yml@sha",
            "secrets": "inherit"
        }}
    });
    let no_inherited = json!({
        "jobs": {"j": {
            "uses": "acme/project/.github/workflows/check.yml@sha"
        }}
    });
    assert_eq!(
        secret_job_violations(&inherited.to_string())?,
        vec!["j: references a secret and runs repository code in \"reusable workflow\"".to_owned()]
    );
    assert_eq!(
        secret_job_violations(&no_inherited.to_string())?,
        Vec::<String>::new()
    );
    Ok(())
}

#[test]
fn secret_expressions_are_detected_only_inside_supported_expression_fields() -> TestResult {
    crate::job_trust_boundary_helpers::command_layer_only(|| -> TestResult {
        let expression = "${{ secrets.KEY }}";
        let cases = [
            ("env", json!({"KEY": expression})),
            ("run", json!(format!("echo {expression}"))),
            ("if", json!("${{ secrets.KEY != '' }}")),
        ];
        for (field, value) in cases {
            let mut step = json!({"name": "build", "run": "cargo build"});
            step[field] = value;
            assert_eq!(
                secret_job_violations(&workflow(step))?,
                vec!["j: references a secret and runs repository code in \"build\"".to_owned()],
                "{field}"
            );
        }
        let with_secret = json!({
            "jobs": {"j": {"steps": [
                {"name": "setup", "uses": "actions/setup-node@sha", "with": {"node-version": expression}},
                {"name": "build", "run": "cargo build"}
            ]}}
        });
        assert_eq!(
            secret_job_violations(&with_secret.to_string())?,
            vec!["j: references a secret and runs repository code in \"build\"".to_owned()]
        );
        let literal = json!({
            "jobs": {"j": {"steps": [
                {"name": "setup", "uses": "actions/setup-node@sha", "with": {"note": "secrets.KEY"}},
                {"name": "build", "run": "cargo build"}
            ]}}
        });
        assert_eq!(
            secret_job_violations(&literal.to_string())?,
            Vec::<String>::new()
        );
        let job_if = json!({
            "jobs": {"j": {
                "if": "${{ secrets.KEY != '' }}",
                "steps": [{"name": "build", "run": "cargo build"}]
            }}
        });
        assert_eq!(
            violations(&job_if.to_string())?,
            vec!["j: \"build\" carries a token".to_owned()]
        );
        Ok(())
    })
}

#[test]
fn a_release_plz_refusal_and_release_that_both_always_run_do_not_form_a_guard() -> TestResult {
    let mut workflow: Value = serde_json::from_str(&workflow(json!({"run": "echo"})))?;
    workflow["jobs"]["j"]["steps"] = json!([
        {"name": "refuse", "run": "velnor-ci release check-config release-plz.toml --repo=\"$REPOSITORY\"", "if": "always()"},
        {"name": "tag", "run": "release-plz release --config release-plz.toml", "if": "always()", "env": {"GITHUB_TOKEN": TOKEN}}
    ]);
    assert_eq!(
        violations(&workflow.to_string())?,
        vec!["j: \"tag\" carries a token".to_owned()]
    );
    let mut unconditional: Value = serde_json::from_str(&workflow.to_string())?;
    for step in unconditional["jobs"]["j"]["steps"]
        .as_array_mut()
        .ok_or("steps")?
    {
        step["if"] = true.into();
    }
    assert_eq!(
        violations(&unconditional.to_string())?,
        vec!["j: \"tag\" carries a token".to_owned()]
    );
    Ok(())
}
