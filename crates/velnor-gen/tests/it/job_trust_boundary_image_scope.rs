// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::facts::TestResult;
use crate::golden::{sample_dirs, samples};
use crate::job_trust_boundary::violations;
use crate::job_trust_boundary_exception_guards::image_publish_guard;
use crate::job_trust_boundary_exceptions::{Exception, Guard, entries, guard};

const SETUP_BUILDX: &str = "docker/setup-buildx-action@";
const BUILD_PUSH: &str = "docker/build-push-action@";
const DOCKER_ENV: [&str; 2] = ["DOCKER_CONTEXT", "BUILDX_BUILDER"];

// Upstream docker/build-push-action inputs, plus case variants and an invented key.
const CANDIDATE_INPUTS: &[&str] = &[
    "add-hosts",
    "allow",
    "annotations",
    "attests",
    "build-args",
    "build-contexts",
    "builder",
    "cache-from",
    "cache-to",
    "cgroup-parent",
    "context",
    "driver",
    "endpoint",
    "file",
    "github-token",
    "labels",
    "load",
    "network",
    "no-cache",
    "no-cache-filters",
    "outputs",
    "platforms",
    "provenance",
    "pull",
    "push",
    "sbom",
    "secret-envs",
    "secret-files",
    "secrets",
    "shm-size",
    "ssh",
    "tags",
    "target",
    "ulimit",
    "x-unknown",
    "Context",
    "CONTEXT",
    "File",
    "Push",
    "Tags",
];

fn image_publish_entries() -> impl Iterator<Item = &'static Exception> {
    entries().filter(|entry| matches!(entry.guard, Guard::ImagePublish))
}

fn load(entry: &Exception) -> Result<(Value, PathBuf), Box<dyn std::error::Error>> {
    let (sample, file) = entry.workflow.split_once('/').ok_or("workflow")?;
    let workflows = samples().join(sample).join("expected/.github/workflows");
    let workflow = crate::yaml_tree::document(&fs::read_to_string(workflows.join(file))?)?;
    Ok((workflow, workflows))
}

fn step_indices(job: &Value, prefix: &str) -> Vec<usize> {
    job["steps"]
        .as_array()
        .map_or_else(Vec::new, |steps| {
            steps
                .iter()
                .enumerate()
                .filter(|(_, step)| {
                    step["uses"]
                        .as_str()
                        .is_some_and(|uses| uses.starts_with(prefix))
                })
                .map(|(index, _)| index)
                .collect()
        })
}

fn publish_step(workflow: &Value, entry: &Exception) -> Result<Value, Box<dyn std::error::Error>> {
    workflow["jobs"][entry.job]["steps"]
        .as_array()
        .and_then(|steps| steps.iter().find(|step| step["name"] == entry.step))
        .cloned()
        .ok_or_else(|| "publish step".into())
}

fn emitted_build_push_inputs(samples_root: &Path) -> Result<(BTreeSet<String>, usize), Box<dyn std::error::Error>> {
    let mut keys = BTreeSet::new();
    let mut steps = 0;
    for dir in sample_dirs(samples_root)? {
        let path = dir.join("expected/.github/workflows/image.yml");
        if !path.exists() {
            continue;
        }
        let workflow = crate::yaml_tree::document(&fs::read_to_string(path)?)?;
        for job in workflow["jobs"].as_object().into_iter().flat_map(|jobs| jobs.values()) {
            for index in step_indices(job, BUILD_PUSH) {
                steps += 1;
                if let Some(with) = job["steps"][index]["with"].as_object() {
                    keys.extend(with.keys().cloned());
                }
            }
        }
    }
    Ok((keys, steps))
}

#[test]
fn image_publish_refuses_docker_environment_overrides_at_every_level() -> TestResult {
    for entry in image_publish_entries() {
        let (workflow, workflows) = load(entry)?;
        assert!(guard(&workflow, entry, &workflows), "{}: control", entry.workflow);
        let job_steps = workflow["jobs"][entry.job]["steps"]
            .as_array()
            .map_or(0, Vec::len);
        for key in DOCKER_ENV {
            let mut levels: Vec<(String, Value)> = Vec::new();
            let mut workflow_level = workflow.clone();
            workflow_level["env"][key] = json!("ssh://builder.example.com");
            levels.push(("workflow".to_owned(), workflow_level));
            let mut job_level = workflow.clone();
            job_level["jobs"][entry.job]["env"][key] = json!("ssh://builder.example.com");
            levels.push(("job".to_owned(), job_level));
            for index in 0..job_steps {
                let mut step_level = workflow.clone();
                step_level["jobs"][entry.job]["steps"][index]["env"][key] =
                    json!("ssh://builder.example.com");
                levels.push((format!("step {index}"), step_level));
            }
            for (level, changed) in &levels {
                assert!(
                    !guard(changed, entry, &workflows),
                    "{}: {key} at the {level} level",
                    entry.workflow
                );
            }
        }
    }
    Ok(())
}

#[test]
fn image_publish_refuses_a_setup_buildx_step_with_any_input_but_the_generated_one() -> TestResult {
    for entry in image_publish_entries() {
        let (workflow, workflows) = load(entry)?;
        assert!(guard(&workflow, entry, &workflows), "{}: control", entry.workflow);
        let indices = step_indices(&workflow["jobs"][entry.job], SETUP_BUILDX);
        assert!(!indices.is_empty(), "{}: no buildx setup step", entry.workflow);
        let mutations = [
            ("endpoint", json!("ssh://builder.example.com")),
            ("driver", json!("remote")),
            ("append", json!("- endpoint=ssh://builder.example.com")),
            ("buildkitd-flags", json!("--allow-insecure-entitlement security.insecure")),
            ("buildkitd-config", json!("[registry]")),
            ("builder", json!("remote")),
            ("version", json!("v0.1.0")),
            ("driver-opts", json!("network=host")),
        ];
        for index in indices {
            for (key, value) in mutations.clone() {
                let mut changed = workflow.clone();
                changed["jobs"][entry.job]["steps"][index]["with"][key] = value;
                assert!(
                    !guard(&changed, entry, &workflows),
                    "{}: {key} on the buildx setup step",
                    entry.workflow
                );
            }
            let mut without_with = workflow.clone();
            without_with["jobs"][entry.job]["steps"][index]["with"] = Value::Null;
            assert!(
                !guard(&without_with, entry, &workflows),
                "{}: no inputs on the buildx setup step",
                entry.workflow
            );
            let mut with_env = workflow.clone();
            with_env["jobs"][entry.job]["steps"][index]["env"] =
                json!({"DOCKER_CONTEXT": "ssh://builder.example.com"});
            assert!(
                !guard(&with_env, entry, &workflows),
                "{}: env on the buildx setup step",
                entry.workflow
            );
        }
    }
    Ok(())
}

#[test]
fn image_publish_accepts_exactly_the_inputs_the_generator_emits() -> TestResult {
    let (emitted, steps) = emitted_build_push_inputs(&samples())?;
    assert!(steps > 0 && !emitted.is_empty(), "no build-push-action steps in the samples");
    let entry = image_publish_entries().next().ok_or("an image publish entry")?;
    let (workflow, _) = load(entry)?;
    let base = publish_step(&workflow, entry)?;
    assert!(image_publish_guard(&base), "control");
    for key in CANDIDATE_INPUTS {
        if *key == "context" {
            continue;
        }
        let mut changed = base.clone();
        changed["with"][*key] = json!("value");
        assert_eq!(
            image_publish_guard(&changed),
            emitted.contains(*key),
            "input {key:?} (emitted by the generator: {})",
            emitted.contains(*key)
        );
    }
    Ok(())
}

#[test]
fn a_docker_context_flag_in_a_run_step_is_repository_code() -> TestResult {
    let workflow = json!({"jobs": {"j": {"steps": [
        {"name": "build", "run": "docker --context remote build ."},
        {"name": "publish", "env": {"GITHUB_TOKEN": "${{ github.token }}"}, "run": "true"}
    ]}}});
    assert_eq!(
        violations(&workflow.to_string())?,
        vec!["j: \"publish\" carries a token".to_owned()]
    );
    Ok(())
}
