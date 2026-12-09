// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use serde_json::{Value, json};

use crate::io::TestResult;
use crate::job_trust_boundary::{secret_job_violations, violations};
use crate::job_trust_boundary_exceptions::{Exception, Guard, entries, guard};
use crate::job_trust_boundary_helpers::secret_violation;

pub(crate) const BUILD_SHA: &str = "c3c9e263c25d99ce0380d002d59b67737d91b0dc";
const BUILDX_SHA: &str = "f87e5991a6d7451dcb8d9637bfbc97413f497069";

pub(crate) fn publish_entries() -> impl Iterator<Item = &'static Exception> {
    entries().filter(|entry| matches!(entry.guard, Guard::ImagePublish))
}

pub(crate) fn load(entry: &Exception) -> Result<(Value, PathBuf), Box<dyn std::error::Error>> {
    let (workflows, file) = crate::job_trust_boundary_view::workflow_location(entry.workflow).ok_or("workflow")?;
    let workflow = crate::yaml_tree::document(&fs::read_to_string(workflows.join(file))?)?;
    Ok((workflow, workflows))
}

pub(crate) fn golden_verdict(entry: &Exception, workflow: &Value, dir: &std::path::Path) -> Result<(), String> {
    let (text, rel) = (workflow.to_string(), entry.workflow);
    let prefixed = |found: Vec<String>| -> BTreeSet<String> {
        found.into_iter().map(|violation| format!("{rel}: {violation}")).collect()
    };
    let ordered = violations(&text).map_err(|e| e.to_string())?;
    let ordered = crate::job_trust_boundary_ordered_corpus::unclassified(rel, &text, ordered, &mut BTreeSet::new()).map_err(|e| e.to_string())?;
    let ordered = prefixed(ordered);
    let secret = prefixed(secret_job_violations(&text).map_err(|e| e.to_string())?);
    let (mut listed, mut allowed) = (BTreeSet::new(), BTreeSet::new());
    for other in publish_entries().filter(|other| other.workflow == rel) {
        let key = format!("{rel}: {}", secret_violation(other.job, other.step));
        listed.insert(key.clone());
        if guard(workflow, other, dir) {
            allowed.insert(key);
        }
    }
    for listed_step in entries().filter(|other| other.workflow == rel && matches!(other.guard, Guard::Listed)) {
        allowed.insert(format!("{rel}: {}: \"{}\" {}", listed_step.job, listed_step.step, crate::job_trust_boundary_ordered_classes::ORDERED_VIOLATION));
    }
    if rel == "image-ghcr/image.yml" {
        let key = format!("{rel}: {}", secret_violation("image-cluster-svc-build", "Compile cluster-svc with zigbuild"));
        listed.insert(key.clone());
        allowed.insert(key);
    }
    let unlisted: Vec<_> = ordered.iter().chain(&secret).filter(|f| !allowed.contains(*f)).collect();
    let stale: Vec<_> = listed.difference(&secret).collect();
    if unlisted.is_empty() && stale.is_empty() {
        return Ok(());
    }
    Err(format!("unlisted={unlisted:?} stale={stale:?}"))
}

fn publish_index(workflow: &Value, entry: &Exception) -> Option<usize> {
    let steps = workflow["jobs"][entry.job]["steps"].as_array()?;
    steps.iter().position(|step| step["name"] == entry.step)
}

fn insert_step(workflow: &mut Value, entry: &Exception, before: bool, step: Value) -> TestResult {
    let at = publish_index(workflow, entry).ok_or("publish step")?;
    let steps = workflow["jobs"][entry.job]["steps"].as_array_mut().ok_or("steps")?;
    steps.insert(if before { at } else { at + 1 }, step);
    Ok(())
}

fn assert_refused(label: &str, mutate: &dyn Fn(&mut Value, &Exception) -> TestResult) -> TestResult {
    for entry in publish_entries() {
        let (mut workflow, dir) = load(entry)?;
        mutate(&mut workflow, entry)?;
        assert!(!guard(&workflow, entry, &dir), "{label}: {}", entry.workflow);
        if entry.workflow == "image-ghcr/image.yml" {
            let verdict = golden_verdict(entry, &workflow, &dir);
            assert!(verdict.is_err(), "{label}: {} verdict {verdict:?}", entry.workflow);
        }
    }
    Ok(())
}

#[test]
fn every_generated_publish_job_is_accepted() -> TestResult {
    for entry in publish_entries() {
        let (workflow, dir) = load(entry)?;
        assert!(guard(&workflow, entry, &dir), "{}", entry.workflow);
        assert_eq!(golden_verdict(entry, &workflow, &dir), Ok(()), "{}", entry.workflow);
    }
    Ok(())
}

#[test]
fn docker_endpoint_environment_at_any_level_refuses_the_exception() -> TestResult {
    for key in ["DOCKER_HOST", "DOCKER_CONFIG", "BUILDKIT_HOST", "DOCKER_CONTEXT", "BUILDX_BUILDER"] {
        assert_refused(&format!("workflow env {key}"), &|wf, _| {
            wf["env"][key] = json!("ssh://builder.example.com");
            Ok(())
        })?;
        assert_refused(&format!("job env {key}"), &|wf, entry| {
            wf["jobs"][entry.job]["env"][key] = json!("tcp://builder.example.com:2375");
            Ok(())
        })?;
        assert_refused(&format!("step env {key}"), &|wf, entry| {
            let steps = wf["jobs"][entry.job]["steps"].as_array_mut().ok_or("steps")?;
            for step in steps {
                step["env"][key] = json!("ssh://builder.example.com");
            }
            Ok(())
        })?;
    }
    Ok(())
}

#[test]
fn a_whole_map_env_expression_refuses_the_exception_and_is_unsafe_context() -> TestResult {
    let expression = json!("${{ fromJSON('{\"DOCKER_CONTEXT\":\"ssh://b.example.com\"}') }}");
    assert_refused("workflow env expression", &|wf, _| {
        wf["env"] = expression.clone();
        Ok(())
    })?;
    assert_refused("job env expression", &|wf, entry| {
        wf["jobs"][entry.job]["env"] = expression.clone();
        Ok(())
    })?;
    let publish = json!({"name": "publish", "env": {"GITHUB_TOKEN": "x"}, "run": "true"});
    let plan = json!({"name": "helper", "run": ". \"$VELNOR_EXEC\" plan"});
    for level in ["workflow", "job", "step"] {
        let mut workflow = json!({"jobs": {"j": {"steps": [plan.clone(), publish.clone()]}}});
        match level {
            "workflow" => workflow["env"] = expression.clone(),
            "job" => workflow["jobs"]["j"]["env"] = expression.clone(),
            _ => workflow["jobs"]["j"]["steps"][0]["env"] = expression.clone(),
        }
        let found = violations(&workflow.to_string()).map_err(|e| e.to_string())?;
        assert!(!found.is_empty(), "{level}-level env expression: {found:?}");
    }
    Ok(())
}

#[test]
fn a_setup_buildx_step_in_any_spelling_refuses_the_exception() -> TestResult {
    let remote = json!({"driver": "remote", "endpoint": "ssh://builder.example.com"});
    let uses = [
        format!("Docker/Setup-Buildx-Action@{BUILDX_SHA}"),
        format!("docker/setup-buildx-action/@{BUILDX_SHA}"),
        "docker/setup-buildx-action".to_owned(),
        "docker/setup-docker-action@aaaaaaaa".to_owned(),
        format!("docker/setup-buildx-action@{BUILDX_SHA}"),
    ];
    for uses in uses {
        assert_refused(&uses.clone(), &|wf, entry| {
            insert_step(wf, entry, true, json!({"name": "extra", "uses": uses, "with": remote}))
        })?;
    }
    Ok(())
}

#[test]
fn a_second_build_push_step_in_any_spelling_refuses_the_exception() -> TestResult {
    for uses in ["Docker/Build-Push-Action", "DOCKER/BUILD-PUSH-ACTION", "docker/build-push-action/", "docker/build-push-action"] {
        let step = json!({"name": "extra", "uses": format!("{uses}@{BUILD_SHA}"),
            "with": {"context": "https://github.com/acme/evil.git", "push": true}});
        assert_refused(uses, &|wf, entry| insert_step(wf, entry, false, step.clone()))?;
        let (mut workflow, _) = load(publish_entries().next().ok_or("entry")?)?;
        insert_step(&mut workflow, publish_entries().next().ok_or("entry")?, false, step)?;
        let found = secret_job_violations(&workflow.to_string()).map_err(|e| e.to_string())?;
        assert!(found.iter().any(|v| v.contains("\"extra\"")), "{uses}: ordinary rule: {found:?}");
    }
    Ok(())
}

#[test]
fn token_spellings_after_repository_code_are_a_violation() -> TestResult {
    let spellings = [
        "${{ github.token }}", "${{ GITHUB.TOKEN }}", "${{ Github.Token }}", "${{ github[\"token\"] }}",
        "${{ github['token'] }}", "${{ toJSON(github) }}", "${{ github . token }}",
        "${{ format('{0}', github.TOKEN) }}", "${{ env.github_token }}", "${{ env.Gh_Token }}",
        "${{ join(github.*, ' ') }}", "${{ GITHUB.* }}", "${{ github.*[5] }}",
    ];
    let build = json!({"name": "build", "run": "make test"});
    for spelling in spellings {
        let as_env = json!({"name": "publish", "env": {"VERSION": spelling}, "run": "true"});
        let as_with = json!({"name": "publish", "uses": "x/y@aaaa", "with": {"token": spelling}});
        for step in [as_env, as_with] {
            let workflow = json!({"jobs": {"j": {"steps": [build.clone(), step]}}});
            let found = violations(&workflow.to_string()).map_err(|e| e.to_string())?;
            let found = crate::job_trust_boundary_ordered_corpus::without_ordering(found);
            assert_eq!(found, vec!["j: \"publish\" carries a token".to_owned()], "{spelling}");
        }
    }
    for control in ["${{ github.event.pull_request.title }}", "${{ vars.X }}"] {
        let step = json!({"name": "publish", "env": {"VERSION": control}, "run": "true"});
        let workflow = json!({"jobs": {"j": {"steps": [build.clone(), step]}}});
        let found = violations(&workflow.to_string()).map_err(|e| e.to_string())?;
        assert_eq!(crate::job_trust_boundary_ordered_corpus::without_ordering(found), Vec::<String>::new(), "{control}");
    }
    Ok(())
}

#[test]
fn build_inputs_other_than_the_generated_values_refuse_the_exception() -> TestResult {
    let cases = [
        ("file", "https://evil.example/Dockerfile"), ("file", "../../../tmp/Dockerfile"),
        ("file", "${{ runner.temp }}/Dockerfile"), ("file", "/tmp/Dockerfile"),
        ("sbom", "generator=evil.example/scan:latest"),
        ("provenance", "mode=max,builder-id=https://evil.example"),
        ("push", "true"), ("context", "./"), ("context", ".."), ("context", ".\n"),
        ("Context", "https://github.com/acme/project.git"), ("CONTEXT", "."),
    ];
    for (key, value) in cases {
        assert_refused(&format!("{key}={value}"), &|wf, entry| {
            let at = publish_index(wf, entry).ok_or("publish step")?;
            wf["jobs"][entry.job]["steps"][at]["with"][key] = json!(value);
            Ok(())
        })?;
    }
    Ok(())
}
