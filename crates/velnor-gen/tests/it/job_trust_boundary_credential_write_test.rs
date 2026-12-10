// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};

use crate::facts::TestResult;
use crate::job_trust_boundary_credential::WRITE_VIOLATION;
use crate::job_trust_boundary_probe::{findings, golden, names, step};

const JOB: &str = "build-app-linux-arm64";
const CODE_STEPS: [&str; 8] = [
    "Make the build tools folder",
    "Write an empty mise config",
    "Write the build tools config",
    "Write the build tools lock",
    "Install the build tools",
    "Add the aarch64-unknown-linux-musl target",
    "Build app for linux-arm64",
    "Pack app-aarch64-unknown-linux-musl.tar.gz",
];

fn build_job() -> Result<Value, Box<dyn std::error::Error>> {
    golden("release-bin", "release.yml")
}

fn expected(job: &str, steps: &[&str]) -> Vec<String> {
    steps.iter().map(|name| format!("{job}: \"{name}\" {WRITE_VIOLATION}")).collect()
}

#[test]
fn every_write_scope_on_a_build_job_reports_each_code_step_with_the_exact_message() -> TestResult {
    let control = findings(&build_job()?)?;
    assert!(control.every().iter().all(|line| !line.starts_with(JOB)), "the unmodified job must report nothing: {:?}", control.every());
    for permissions in [
        json!({"contents": "write"}),
        json!({"packages": "write"}),
        json!({"pull-requests": "write"}),
        json!({"actions": "write"}),
    ] {
        let mut workflow = build_job()?;
        workflow["jobs"][JOB]["permissions"] = permissions.clone();
        assert_eq!(findings(&workflow)?.write, expected(JOB, &CODE_STEPS), "{permissions}");
    }
    for permissions in [json!({"contents": "read", "id-token": "none"}), json!({"contents": "read", "attestations": "read"})] {
        let mut workflow = build_job()?;
        workflow["jobs"][JOB]["permissions"] = permissions.clone();
        assert_eq!(findings(&workflow)?.write, Vec::<String>::new(), "{permissions}");
    }
    Ok(())
}

#[test]
fn write_all_is_flagged_on_the_build_job_before_and_after() -> TestResult {
    let mut workflow = build_job()?;
    workflow["jobs"][JOB]["permissions"] = json!("write-all");
    let found = findings(&workflow)?.every();
    for name in CODE_STEPS {
        assert!(names(&found, JOB, name), "write-all must be reported for {name}: {found:?}");
    }
    Ok(())
}

fn synthetic(permissions: Value, extra: Vec<Value>) -> Result<Value, Box<dyn std::error::Error>> {
    let checkout = step(&build_job()?, JOB, "Check out")?;
    let mut steps = vec![checkout];
    steps.extend(extra);
    let mut workflow = json!({"on": "push", "permissions": {}, "jobs": {"j": {"steps": steps}}});
    workflow["jobs"]["j"]["permissions"] = permissions;
    Ok(workflow)
}

#[test]
fn a_write_job_that_builds_is_reported_and_a_plumbing_checkout_alone_is_not() -> TestResult {
    let grants = json!({"contents": "write", "packages": "write", "pull-requests": "write"});
    let build = json!({"name": "build", "run": "cargo build"});
    assert_eq!(findings(&synthetic(grants.clone(), vec![build])?)?.write, expected("j", &["build"]));
    assert_eq!(findings(&synthetic(grants, vec![])?)?.write, Vec::<String>::new(), "the pinned checkout alone is plumbing");
    Ok(())
}

#[test]
fn a_reusable_workflow_call_in_a_write_job_is_reported_local_and_remote() -> TestResult {
    let grants = json!({"contents": "write", "packages": "write", "pull-requests": "write"});
    let local = json!({"on": "push", "jobs": {"call": {"uses": "./.github/workflows/handwritten.yml", "permissions": grants.clone()}}});
    let found = findings(&local)?.every();
    assert!(!about_job(&found, "call").is_empty(), "the local call is reported today and after: {found:?}");
    let remote = json!({"on": "push", "jobs": {"call": {"uses": "acme/repo/.github/workflows/x.yml@3d3c42e5aac5ba805825da76410c181273ba90b1", "permissions": grants}}});
    assert_eq!(findings(&remote)?.write, vec![format!("call: reusable workflow {WRITE_VIOLATION}")]);
    let read_only = json!({"on": "push", "jobs": {"call": {"uses": "acme/repo/.github/workflows/x.yml@3d3c42e5aac5ba805825da76410c181273ba90b1", "permissions": {"contents": "read"}}}});
    assert_eq!(findings(&read_only)?.write, Vec::<String>::new());
    Ok(())
}

fn about_job(found: &[String], job: &str) -> Vec<String> {
    crate::job_trust_boundary_probe::about(found, job)
}

#[test]
fn other_ways_to_run_repository_code_in_a_write_job_are_reported() -> TestResult {
    let grants = json!({"contents": "write"});
    for (label, probe) in [
        ("a third-party action", json!({"name": "pr", "uses": "peter-evans/create-pull-request@v6"})),
        ("a local action", json!({"name": "local", "uses": "./.github/actions/x"})),
        ("a checkout that persists the token", json!({"name": "again", "uses": "actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1", "with": {"persist-credentials": true}})),
        ("a docker build", json!({"name": "image", "uses": "docker/build-push-action@c3c9e263c25d99ce0380d002d59b67737d91b0dc"})),
    ] {
        let name = probe["name"].as_str().ok_or("name")?.to_owned();
        assert_eq!(findings(&synthetic(grants.clone(), vec![probe])?)?.write, expected("j", &[&name]), "{label}");
    }
    Ok(())
}

#[test]
fn the_attest_family_job_with_a_write_grant_and_a_build_is_reported() -> TestResult {
    let mut workflow = golden("release-bin-app-slug", "release.yml")?;
    workflow["jobs"]["verify-family"]["permissions"] = json!({"attestations": "read", "contents": "write"});
    let steps = workflow["jobs"]["verify-family"]["steps"].as_array_mut().ok_or("steps")?;
    steps.push(json!({"name": "Build", "run": "cargo build"}));
    assert_eq!(findings(&workflow)?.write, expected("verify-family", &["Build"]));
    Ok(())
}

#[test]
fn workflow_level_permissions_are_inherited_and_a_job_override_wins() -> TestResult {
    let mut inherited = build_job()?;
    inherited["permissions"] = json!({"contents": "write"});
    inherited["jobs"][JOB].as_object_mut().ok_or("job")?.remove("permissions");
    assert_eq!(findings(&inherited)?.write.iter().filter(|line| line.starts_with(JOB)).count(), CODE_STEPS.len());
    let mut overridden = build_job()?;
    overridden["permissions"] = json!({"contents": "write"});
    overridden["jobs"][JOB]["permissions"] = json!({"contents": "read"});
    assert!(!findings(&overridden)?.write.iter().any(|line| line.starts_with(JOB)));
    Ok(())
}

#[test]
fn a_job_without_permissions_at_any_level_gets_the_repository_default_which_is_write() -> TestResult {
    let mut absent = build_job()?;
    absent.as_object_mut().ok_or("workflow")?.remove("permissions");
    absent["jobs"][JOB].as_object_mut().ok_or("job")?.remove("permissions");
    assert_eq!(
        findings(&absent)?.write.into_iter().filter(|line| line.starts_with(JOB)).collect::<Vec<_>>(),
        expected(JOB, &CODE_STEPS)
    );
    let mut job_read = absent.clone();
    job_read["jobs"][JOB]["permissions"] = json!({"contents": "read"});
    assert!(!findings(&job_read)?.write.iter().any(|line| line.starts_with(JOB)), "control: contents read at the job");
    let mut workflow_read = absent;
    workflow_read["permissions"] = json!({"contents": "read"});
    assert!(!findings(&workflow_read)?.write.iter().any(|line| line.starts_with(JOB)), "control: contents read at the workflow");
    Ok(())
}
