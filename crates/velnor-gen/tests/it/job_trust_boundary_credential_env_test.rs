// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};

use crate::facts::TestResult;
use crate::job_trust_boundary_credential::job_envs;
use crate::job_trust_boundary_probe::{findings, golden, insert_after, names, step};

const PROBES: [(&str, &str); 11] = [
    ("SHELLOPTS", "xtrace"),
    ("PS4", "$(./evil.sh)"),
    ("GIT_CONFIG_COUNT", "1"),
    ("GIT_CONFIG_KEY_0", "core.hooksPath"),
    ("GIT_CONFIG_VALUE_0", "./hooks"),
    ("BASH_FUNC_git%%", "() { ./x.sh; }"),
    ("LD_LIBRARY_PATH", "./lib"),
    ("GIT_EXEC_PATH", "./bin"),
    ("HOME", "./home"),
    ("MISE_CONFIG_DIR", "./mise"),
    ("MISE_NO_CONFIG", "0"),
];

fn flagged(found: &[String], job: &str, name: &str) -> bool {
    found.iter().any(|line| line.starts_with(&format!("{job}: env {name}=")) && line.ends_with("is not a reviewed credentialed-job env"))
}

fn probe_scopes(sample: &str, file: &str, job: &str, extra: &[(&str, &str)]) -> TestResult {
    let base = golden(sample, file)?;
    assert!(findings(&base)?.env.is_empty(), "{sample}/{file}: the unmodified golden has no env violation");
    for (name, value) in PROBES.iter().chain(extra) {
        for scope in ["job", "workflow"] {
            let mut workflow = base.clone();
            match scope {
                "job" => workflow["jobs"][job]["env"][*name] = json!(value),
                _ => workflow["env"][*name] = json!(value),
            }
            let found = findings(&workflow)?.env;
            assert!(flagged(&found, job, name), "{job}: {scope} env {name}={value} is not reported: {found:?}");
        }
    }
    Ok(())
}

#[test]
fn a_secret_holding_release_job_reports_every_probe_at_job_and_workflow_scope() -> TestResult {
    let before = findings(&golden("release-bin", "release.yml")?)?.every();
    let mut workflow = golden("release-bin", "release.yml")?;
    workflow["jobs"]["release-pr"]["env"]["BASH_ENV"] = json!("./evil.sh");
    let after = findings(&workflow)?.every();
    assert!(after.len() > before.len(), "control: BASH_ENV changes the findings of the scans together: {after:?}");
    probe_scopes("release-bin", "release.yml", "release-pr", &[("BASH_ENV", "./evil.sh")])
}

#[test]
fn a_token_referencing_job_without_a_secret_reports_every_probe() -> TestResult {
    probe_scopes("release-bin-app-slug", "release.yml", "verify-family", &[("BASH_ENV", "./evil.sh")])
}

#[test]
fn a_synthetic_secret_job_reports_the_probes_that_the_old_denylist_missed() -> TestResult {
    let mint = json!({"name": "mint", "env": {"K": "${{ secrets.K }}"}, "run": "echo x"});
    let build = json!({"name": "build", "run": "make test"});
    for (name, value) in [("GIT_EXEC_PATH", "./bin"), ("LD_LIBRARY_PATH", "./lib"), ("HOME", "./home")] {
        for scope in ["job", "workflow"] {
            let mut workflow = json!({"on": "push", "permissions": {"contents": "read"}, "jobs": {"j": {"steps": [mint.clone(), build.clone()]}}});
            match scope {
                "job" => workflow["jobs"]["j"]["env"] = json!({name: value}),
                _ => workflow["env"] = json!({name: value}),
            }
            assert!(flagged(&findings(&workflow)?.env, "j", name), "{scope} {name}");
        }
    }
    Ok(())
}

#[test]
fn every_reviewed_row_is_accepted_and_a_changed_value_is_reported() -> TestResult {
    let rows = job_envs();
    assert!(rows.len() >= 15, "{rows:?}");
    let mut sorted = rows.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(rows, sorted, "job_envs.txt must be sorted and without duplicates");
    for (name, value) in rows {
        for (label, value) in [("the row", value.to_owned()), ("a changed value", format!("{value}x"))] {
            let workflow = json!({"on": "push", "permissions": {"contents": "write"}, "jobs": {"j": {"env": {name: value}, "steps": [{"name": "build", "run": "make"}]}}});
            let reported = flagged(&findings(&workflow)?.env, "j", name);
            assert_eq!(reported, label == "a changed value", "{name} with {label}");
        }
    }
    Ok(())
}

#[test]
fn a_blank_value_needs_no_row() -> TestResult {
    let workflow = json!({"on": "push", "permissions": {"contents": "write"}, "jobs": {"j": {"env": {"GH_TOKEN": ""}, "steps": [{"name": "build", "run": "make"}]}}});
    assert_eq!(findings(&workflow)?.env, Vec::<String>::new());
    Ok(())
}

#[test]
fn a_null_or_empty_path_is_reported_at_job_and_workflow_scope() -> TestResult {
    for blank in [Value::Null, json!("")] {
        for scope in ["job", "workflow"] {
            let mut workflow = json!({"on": "push", "permissions": {"contents": "write"}, "jobs": {"j": {"steps": [{"name": "build", "run": "make"}]}}});
            match scope {
                "job" => workflow["jobs"]["j"]["env"] = json!({"PATH": blank.clone()}),
                _ => workflow["env"] = json!({"PATH": blank.clone()}),
            }
            let found = findings(&workflow)?.env;
            assert!(flagged(&found, "j", "PATH"), "{scope} PATH={blank} is not reported: {found:?}");
        }
    }
    Ok(())
}

fn with_probe(probe: Value, name: &str) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let mut workflow = golden("release-bin", "release.yml")?;
    let anchor = "Make the build tools folder";
    let mut probe = probe;
    probe["name"] = json!(name);
    insert_after(&mut workflow, "build-app-linux-arm64", anchor, probe)?;
    Ok(findings(&workflow)?.token)
}

#[test]
fn the_whole_github_context_is_a_token_in_every_spelling() -> TestResult {
    let job = "build-app-linux-arm64";
    for (label, probe) in [
        ("a bare context in run", json!({"run": "echo '${{ github }}'"})),
        ("a format of the context in run", json!({"run": "echo '${{ format('{0}', github) }}'"})),
        ("a bare context in env", json!({"env": {"CTX": "${{ github }}"}, "run": "echo ok"})),
        ("toJSON, caught today", json!({"run": "echo '${{ toJSON(github) }}'"})),
    ] {
        let found = with_probe(probe, "Dump")?;
        assert!(names(&found, job, "Dump"), "{label}: {found:?}");
    }
    for (label, probe) in [
        ("github.sha", json!({"env": {"CTX": "${{ github.sha }}"}, "run": "echo ok"})),
        ("a github property in run", json!({"run": "echo '${{ github.repository }}'"})),
    ] {
        let found = with_probe(probe, "Dump")?;
        assert!(!names(&found, job, "Dump"), "{label} is not a token: {found:?}");
    }
    assert!(step(&golden("release-bin", "release.yml")?, job, "Check out").is_ok());
    Ok(())
}
