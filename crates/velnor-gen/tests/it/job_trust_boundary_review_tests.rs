// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};

use crate::facts::TestResult;
use crate::job_trust_boundary::{secret_job_violations, violations};
use crate::job_trust_boundary_credential::{WRITE_VIOLATION, write_job_violations};

#[test]
fn a_revoke_step_after_repository_code_carries_the_app_token() -> TestResult {
    crate::job_trust_boundary_helpers::command_layer_only(|| -> TestResult {
        let mut workflow = json!({"jobs": {"j": {"steps": [
            {"name": "build", "run": "cargo build"},
            {"name": "revoke", "run": "velnor-ci revoke-token",
             "env": {"VELNOR_APP_TOKEN": "${{ steps.app.outputs.token }}"}}
        ]}}});
        assert_eq!(
            violations(&workflow.to_string())?,
            vec!["j: \"revoke\" carries a token".to_owned()]
        );
        workflow["jobs"]["j"]["steps"] = json!([
            {"name": "revoke", "run": "velnor-ci revoke-token",
             "env": {"VELNOR_APP_TOKEN": "${{ steps.app.outputs.token }}"}},
            {"name": "build", "run": "cargo build"}
        ]);
        assert_eq!(violations(&workflow.to_string())?, Vec::<String>::new());
        Ok(())
    })
}

const REFUSAL: &str = "velnor-ci release check-config release-plz.toml --tag-pattern release-plz.toml 'app-v{{ version }}' --tag-pattern release-plz.toml '{{ package }}-v{{ version }}' --branch-prefix release-plz.toml release-plz- --repo=\"$REPOSITORY\" --manifests";
const GENERATED_RELEASE: &str = "\"$RUNNER_TEMP/release-plz\" release-pr --forge github --manifest-path Cargo.toml --config release-plz.toml";

fn guarded_release(run: &str) -> String {
    json!({"jobs": {"j": {"steps": [
        {"name": "refuse", "run": REFUSAL},
        {"name": "tag", "run": run, "env": {"GITHUB_TOKEN": "${{ github.token }}"}}
    ]}}})
    .to_string()
}

#[test]
fn release_refusal_never_trusts_another_binary_or_directory() -> TestResult {
    crate::job_trust_boundary_helpers::command_layer_only(|| -> TestResult {
        let expected = vec!["j: \"tag\" carries a token".to_owned()];
        assert_eq!(
            violations(&guarded_release(GENERATED_RELEASE))?,
            Vec::<String>::new()
        );
        for run in [
            GENERATED_RELEASE.replace("\"$RUNNER_TEMP/release-plz\"", "./release-plz"),
            GENERATED_RELEASE.replace("\"$RUNNER_TEMP/release-plz\"", "release-plz"),
            format!("env -C app {GENERATED_RELEASE}"),
            format!("env --chdir=app {GENERATED_RELEASE}"),
            format!("env --chdir app {GENERATED_RELEASE}"),
            format!("{GENERATED_RELEASE} --config app/release-plz.toml"),
        ] {
            assert_eq!(violations(&guarded_release(&run))?, expected, "{run}");
        }
        Ok(())
    })
}

#[test]
fn a_refusal_with_a_custom_shell_does_not_guard_the_release() -> TestResult {
    crate::job_trust_boundary_helpers::command_layer_only(|| -> TestResult {
        let mut workflow: Value = serde_json::from_str(&guarded_release(GENERATED_RELEASE))?;
        assert_eq!(violations(&workflow.to_string())?, Vec::<String>::new());
        workflow["jobs"]["j"]["steps"][0]["shell"] = json!("./scripts/shell {0}");
        assert_eq!(
            violations(&workflow.to_string())?,
            vec!["j: \"tag\" carries a token".to_owned()]
        );
        Ok(())
    })
}

#[test]
fn inherited_and_write_all_permissions_reach_the_build() -> TestResult {
    let expected = vec![format!("j: \"build\" {WRITE_VIOLATION}")];
    for permissions in [
        json!({"id-token": "write"}),
        json!({"attestations": "write"}),
        json!({"contents": "write"}),
        json!("write-all"),
    ] {
        let workflow = json!({"permissions": permissions, "jobs": {"j": {"steps": [{"name": "build", "run": "cargo build"}]}}});
        assert_eq!(write_job_violations(&workflow.to_string())?, expected, "{workflow}");
    }
    let job_write_all = json!({"jobs": {"j": {"permissions": "write-all", "steps": [{"name": "build", "run": "cargo build"}]}}});
    assert_eq!(write_job_violations(&job_write_all.to_string())?, expected);
    let overridden = json!({"permissions": "write-all", "jobs": {"j": {"permissions": {"contents": "read"}, "steps": [{"name": "build", "run": "cargo build"}]}}});
    assert_eq!(write_job_violations(&overridden.to_string())?, Vec::<String>::new());
    Ok(())
}

#[test]
fn docker_contexts_including_urls_run_repository_code() -> TestResult {
    let expected = vec!["j: \"build\" carries a token".to_owned()];
    for context in [
        Value::Null,
        json!("./app"),
        json!("app"),
        json!("/workspace/app"),
        json!("https://github.com/acme/project.git"),
        json!("http://example.com/context.tar.gz"),
        json!("git://github.com/acme/project.git"),
        json!("https://github.com/acme/project.git#main"),
        json!("${{ inputs.context }}"),
    ] {
        let mut step = json!({"name": "build", "uses": "docker/build-push-action@sha", "env": {"GITHUB_TOKEN": "${{ github.token }}"}});
        if !context.is_null() {
            step["with"] = json!({"context": context});
        }
        let workflow = json!({"jobs": {"j": {"steps": [step]}}});
        assert_eq!(violations(&workflow.to_string())?, expected, "{workflow}");
    }
    for run in [
        "docker build ./app",
        "docker buildx build ./app",
        "docker buildx build",
    ] {
        let workflow = json!({"jobs": {"j": {"steps": [{"name": "build", "run": run, "env": {"GITHUB_TOKEN": "${{ github.token }}"}}]}}});
        assert_eq!(violations(&workflow.to_string())?, expected, "{run}");
    }
    let remote = json!({"jobs": {"j": {"steps": [{"name": "build", "uses": "docker/build-push-action@sha", "with": {"context": "https://github.com/acme/project.git"}, "env": {"GITHUB_TOKEN": "${{ github.token }}"}}]}}});
    assert_eq!(violations(&remote.to_string())?, expected);
    Ok(())
}

#[test]
fn registry_credentials_with_whitespace_in_secret_access_are_detected() -> TestResult {
    let mut workflow = json!({"jobs": {"j": {
        "container": {"image": "alpine:3.24.4@sha256:0f49f331d9212aff11b932863be4eb01cdf962969aa86dab7d1ee21ac6f5f52b", "credentials": {"password": "public"}},
        "steps": [{"name": "build", "run": "cargo build"}]
    }}});
    assert_eq!(secret_job_violations(&workflow.to_string())?, Vec::<String>::new());
    workflow["jobs"]["j"]["container"]["credentials"]["password"] =
        json!("${{ secrets\t['REGISTRY'] }}");
    assert_eq!(
        secret_job_violations(&workflow.to_string())?,
        vec!["j: references a secret and runs repository code in \"build\"".to_owned()]
    );
    Ok(())
}
