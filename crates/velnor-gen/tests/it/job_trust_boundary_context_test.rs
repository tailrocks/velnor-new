// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;

use serde_json::{Value, json};

use crate::facts::TestResult;
use crate::golden::samples;
use crate::job_trust_boundary::violations;

fn guarded(step: &Value) -> Value {
    json!({"jobs": {"j": {"steps": [step, {
        "name": "publish", "env": {"GITHUB_TOKEN": "${{ github.token }}"}
    }]}}})
}

fn assert_token_violation(workflow: &Value, case: &str) -> TestResult {
    assert_eq!(
        violations(&workflow.to_string())?,
        vec!["j: \"publish\" carries a token".to_owned()],
        "{case}"
    );
    Ok(())
}

#[test]
fn effective_shell_launcher_and_container_are_part_of_the_execution_context() -> TestResult {
    crate::job_trust_boundary_helpers::command_layer_only(|| -> TestResult {
        let base = guarded(&json!({"name": "helper", "run": ". \"$VELNOR_EXEC\" plan"}));
        assert_eq!(violations(&base.to_string())?, Vec::<String>::new());
        for (case, level) in [
            ("workflow env", "workflow_env"),
            ("job env", "job_env"),
            ("step env", "step_env"),
            ("helper tool", "helper_env"),
            ("workflow shell", "workflow_shell"),
            ("job shell", "job_shell"),
            ("step shell", "step_shell"),
            ("container", "container"),
        ] {
            let mut changed = base.clone();
            match level {
                "workflow_env" => changed["env"] = json!({"VELNOR_EXEC": "./launcher"}),
                "job_env" => changed["jobs"]["j"]["env"] = json!({"VELNOR_EXEC": "./launcher"}),
                "step_env" => {
                    changed["jobs"]["j"]["steps"][0]["env"] = json!({"VELNOR_EXEC": "./launcher"});
                }
                "helper_env" => {
                    changed["jobs"]["j"]["steps"][0]["env"] = json!({"VELNOR_HELPER_CP": "./cp"});
                }
                "workflow_shell" => changed["defaults"] = json!({"run": {"shell": "./shell {0}"}}),
                "job_shell" => {
                    changed["jobs"]["j"]["defaults"] = json!({"run": {"shell": "./shell {0}"}});
                }
                "step_shell" => changed["jobs"]["j"]["steps"][0]["shell"] = json!("./shell {0}"),
                "container" => changed["jobs"]["j"]["container"] = json!("alpine"),
                _ => unreachable!(),
            }
            assert_token_violation(&changed, case)?;
        }
        Ok(())
    })
}

#[test]
fn installer_launcher_must_match_the_generated_payload() -> TestResult {
    crate::job_trust_boundary_helpers::command_layer_only(|| -> TestResult {
        let path = samples().join("image-private-handoff/expected/.github/workflows/ci.yml");
        let parsed = crate::yaml_tree::document(&fs::read_to_string(path)?)?;
        let step = parsed["jobs"]
            .as_object()
            .ok_or("jobs")?
            .values()
            .flat_map(|job| job["steps"].as_array().into_iter().flatten())
            .find(|step| step["run"] == "eval \"$VELNOR_HELPER_INSTALL_LAUNCHER\"")
            .cloned()
            .ok_or("installer")?;
        assert_eq!(
            violations(&guarded(&step).to_string())?,
            Vec::<String>::new()
        );
        for variable in ["VELNOR_HELPER_LAUNCHER", "VELNOR_HELPER_SHA256"] {
            let mut changed = step.clone();
            changed["env"][variable] = json!("make test");
            assert_token_violation(&guarded(&changed), variable)?;
        }
        Ok(())
    })
}

#[test]
fn an_action_in_a_job_container_is_repository_code() -> TestResult {
    crate::job_trust_boundary_helpers::command_layer_only(|| -> TestResult {
        let action = json!({"name": "build", "uses": "actions/setup-node@sha", "env": {"GITHUB_TOKEN": "${{ github.token }}"}});
        let mut workflow = json!({"jobs": {"j": {"steps": [action]}}});
        assert_eq!(violations(&workflow.to_string())?, Vec::<String>::new());
        workflow["jobs"]["j"]["container"] = json!("alpine");
        assert_eq!(
            violations(&workflow.to_string())?,
            vec!["j: \"build\" carries a token"]
        );
        Ok(())
    })
}

#[test]
fn helper_option_values_and_tar_members_fail_closed() -> TestResult {
    crate::job_trust_boundary_helpers::command_layer_only(|| -> TestResult {
        let safe = [
            ". \"$VELNOR_EXEC\" plan --full",
            "tar -xzf dist/app-x86_64-unknown-linux-musl.tar.gz -C binary/app-x86_64-unknown-linux-musl.tar.gz app",
            "printf '%s  %s/release-plz.tar.gz\\n' f4b0cc404cd9a58cd1b33f49e439bba65186773f63e323ea47f3ea57e557a3d3 \"$RUNNER_TEMP\" > \"$RUNNER_TEMP/release-plz.sha256\"",
        ];
        for run in safe {
            assert!(
                violations(&guarded(&json!({"name": "helper", "run": run})).to_string())?
                    .is_empty(),
                "{run}"
            );
        }
        for run in [
            ". \"$VELNOR_EXEC\" inputs save --target-dir \"${{ inputs.command }}\"",
            ". \"$VELNOR_EXEC\" inputs save --target-dir unexpected",
            ". \"$CUSTOM_EXEC\" plan",
            "rustup toolchain install stable --profile minimal --no-self-update",
            "tar -xzf dist/app-x86_64-unknown-linux-musl.tar.gz -C binary/app-x86_64-unknown-linux-musl.tar.gz --to-command sh",
            "tar -xzf dist/app-x86_64-unknown-linux-musl.tar.gz -C binary/app-x86_64-unknown-linux-musl.tar.gz other",
            "printf '%s  %s/release-plz.tar.gz\\n' 0000000000000000000000000000000000000000000000000000000000000000 \"$RUNNER_TEMP\" > \"$RUNNER_TEMP/release-plz.sha256\"",
        ] {
            assert_token_violation(&guarded(&json!({"name": "helper", "run": run})), run)?;
        }
        Ok(())
    })
}

#[test]
fn tar_options_at_any_scope_make_generated_extraction_repository_code() -> TestResult {
    crate::job_trust_boundary_helpers::command_layer_only(|| -> TestResult {
        let run = "tar --extract --gzip --file \"$RUNNER_TEMP/release-plz.tar.gz\" --directory \"$RUNNER_TEMP\" release-plz";
        let base = guarded(&json!({"name": "extract", "run": run}));
        assert_eq!(violations(&base.to_string())?, Vec::<String>::new());
        for scope in ["step", "job", "workflow"] {
            for value in [json!("--to-command=sh"), json!(""), Value::Null] {
                let mut changed = base.clone();
                match scope {
                    "step" => {
                        changed["jobs"]["j"]["steps"][0]["env"] = json!({"TAR_OPTIONS": value});
                    }
                    "job" => changed["jobs"]["j"]["env"] = json!({"TAR_OPTIONS": value}),
                    "workflow" => changed["env"] = json!({"TAR_OPTIONS": value}),
                    _ => unreachable!(),
                }
                assert_token_violation(&changed, scope)?;
            }
        }
        Ok(())
    })
}

#[test]
fn startup_and_loader_variables_at_job_or_workflow_scope_are_unreviewed_env_of_a_token_job()
-> TestResult {
    let base = guarded(&json!({"name": "helper", "run": ". \"$VELNOR_EXEC\" plan"}));
    for key in [
        "BASH_ENV",
        "PATH",
        "ENV",
        "LD_PRELOAD",
        "DYLD_INSERT_LIBRARIES",
        "NODE_OPTIONS",
        "PERL5OPT",
        "PERL5LIB",
    ] {
        for scope in ["workflow", "job"] {
            let mut changed = base.clone();
            match scope {
                "workflow" => changed["env"] = json!({(key): "./injected"}),
                _ => changed["jobs"]["j"]["env"] = json!({(key): "./injected"}),
            }
            assert_eq!(
                crate::job_trust_boundary_credential::credential_env_violations(
                    &changed.to_string()
                )?,
                vec![format!(
                    "j: env {key}=./injected is not a reviewed credentialed-job env"
                )],
                "{scope} {key}"
            );
        }
    }
    Ok(())
}
