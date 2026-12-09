// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};

use crate::facts::TestResult;
use crate::golden_modes::copy;
use crate::job_trust_boundary_exceptions::{Exception, Guard, entries, guard};
use crate::job_trust_boundary_view::{REPOSITORY_WORKFLOWS_ROOT, workflow_location};

const SECRET_SCAN: &str = "job_trust_boundary::no_job_that_references_a_secret_runs_repository_code";
const TOKEN_SCAN: &str = "job_trust_boundary::no_token_or_verdict_step_follows_repository_code_in_the_same_job";

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Result<Self, Box<dyn std::error::Error>> {
        let path = std::env::temp_dir().join(format!("velnor-gen-exception-{tag}-{}", std::process::id()));
        if path.exists() {
            fs::remove_dir_all(&path)?;
        }
        fs::create_dir_all(&path)?;
        Ok(Self(path))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).ok();
    }
}

fn load(entry: &Exception) -> Result<(Value, PathBuf), Box<dyn std::error::Error>> {
    let (dir, file) = workflow_location(entry.workflow).ok_or("workflow")?;
    Ok((crate::yaml_tree::document(&fs::read_to_string(dir.join(file))?)?, dir))
}

fn job_level(entry: &Exception) -> bool {
    matches!(entry.guard, Guard::ImagePublish | Guard::BuildAssets)
}

fn step_position(workflow: &Value, entry: &Exception) -> Option<usize> {
    workflow["jobs"][entry.job]["steps"]
        .as_array()?
        .iter()
        .position(|step| step["name"] == entry.step)
}

fn step_mutants(workflow: &Value, entry: &Exception) -> Vec<(String, Value)> {
    let Some(at) = step_position(workflow, entry) else {
        return Vec::new();
    };
    let step = workflow["jobs"][entry.job]["steps"][at].clone();
    let edit = |label: &str, change: &dyn Fn(&mut Value)| {
        let mut mutant = workflow.clone();
        change(&mut mutant["jobs"][entry.job]["steps"][at]);
        (label.to_owned(), mutant)
    };
    let mut mutants = vec![
        edit("the body is replaced by a build", &|step| {
            *step = json!({"name": entry.step, "run": "cargo build"});
        }),
        edit("an unknown key", &|step| step["frobnicate"] = json!("y")),
        edit("an env pair", &|step| step["env"]["FOO"] = json!("y")),
        edit("a shell", &|step| step["shell"] = json!("bash")),
        edit("continue-on-error", &|step| {
            step["continue-on-error"] = json!(step["continue-on-error"] != true);
        }),
        edit("working-directory", &|step| {
            let current = step["working-directory"].as_str().unwrap_or("subdirectory").to_owned();
            step["working-directory"] = json!(format!("{current}x"));
        }),
        edit("timeout-minutes", &|step| {
            step["timeout-minutes"] = json!(step["timeout-minutes"].as_i64().unwrap_or(0) + 1);
        }),
        edit("an if", &|step| step["if"] = json!("false")),
    ];
    for (key, value) in step.as_object().into_iter().flatten() {
        if key == "name" {
            continue;
        }
        if let Some(object) = value.as_object() {
            for inner in object.keys() {
                let label = format!("{key}.{inner} changed");
                mutants.push(edit(&label, &|step| {
                    let text = step[key][inner].as_str().unwrap_or_default().to_owned();
                    step[key][inner] = json!(format!("{text}x"));
                }));
            }
        } else {
            mutants.push(edit(&format!("{key} changed"), &|step| {
                let text = step[key].as_str().unwrap_or_default().to_owned();
                step[key] = json!(format!("{text}x"));
            }));
        }
    }
    let mut twin = workflow.clone();
    let steps = twin["jobs"][entry.job]["steps"].as_array_mut();
    if let Some(steps) = steps {
        steps.push(json!({"name": entry.step, "run": "cargo build"}));
    }
    mutants.push(("a second step with the same name and another body".to_owned(), twin));
    mutants
}

fn context_mutants(workflow: &Value, entry: &Exception) -> Vec<(String, Value)> {
    let edit = |label: &str, change: &dyn Fn(&mut Value)| {
        let mut mutant = workflow.clone();
        change(&mut mutant);
        (label.to_owned(), mutant)
    };
    let job = |key: &'static str, value: Value| {
        let label = format!("job {key}");
        edit(&label, &|workflow| workflow["jobs"][entry.job][key] = value.clone())
    };
    let top = |key: &'static str, value: Value| {
        let label = format!("workflow {key}");
        edit(&label, &|workflow| workflow[key] = value.clone())
    };
    vec![
        job("env", json!({"RUSTUP_TOOLCHAIN": "x"})),
        job("continue-on-error", json!(true)),
        job("services", json!({"db": {"image": "x"}})),
        job("container", json!("x")),
        job("strategy", json!({"matrix": {"x": [1]}})),
        job("timeout-minutes", json!(1)),
        job("defaults", json!({"run": {"working-directory": "x"}})),
        job("runs-on", json!("x")),
        job("needs", json!(["x"])),
        top("env", json!({"RUSTC_WRAPPER": "./x"})),
        top("defaults", json!({"run": {"shell": "bash"}})),
        top("permissions", json!("write-all")),
        top("on", json!({"pull_request_target": {}})),
    ]
}

fn job_mutants(workflow: &Value, entry: &Exception) -> Vec<(String, Value)> {
    let mut mutants = Vec::new();
    let steps = workflow["jobs"][entry.job]["steps"].as_array().map_or(0, Vec::len);
    for (label, position) in [("first", 0), ("last", steps)] {
        let mut mutant = workflow.clone();
        if let Some(list) = mutant["jobs"][entry.job]["steps"].as_array_mut() {
            list.insert(position.min(list.len()), json!({"name": "extra", "run": "cargo build"}));
            mutants.push((format!("a build step added {label}"), mutant));
        }
    }
    for at in 0..steps {
        let mut mutant = workflow.clone();
        mutant["jobs"][entry.job]["steps"][at]["env"]["FOO"] = json!("y");
        mutants.push((format!("an env pair on step {at}"), mutant));
        let mut mutant = workflow.clone();
        if let Some(list) = mutant["jobs"][entry.job]["steps"].as_array_mut() {
            list.remove(at);
            mutants.push((format!("step {at} removed"), mutant));
        }
    }
    if steps == 0 {
        let mut mutant = workflow.clone();
        mutant["jobs"][entry.job]["with"]["extra-input"] = json!("y");
        mutants.push(("an extra with key".to_owned(), mutant));
        let mut mutant = workflow.clone();
        mutant["jobs"][entry.job]["secrets"] = json!("inherit");
        mutants.push(("inherited secrets".to_owned(), mutant));
    }
    mutants
}

fn accepted_mutants(entry: &Exception, mutants: Vec<(String, Value)>, dir: &Path) -> Vec<String> {
    mutants
        .into_iter()
        .filter(|(_, mutant)| guard(mutant, entry, dir))
        .map(|(label, _)| format!("{} / {} / {}: {label}", entry.workflow, entry.job, entry.step))
        .collect()
}

#[test]
fn every_exception_is_allowed_on_the_committed_workflows() -> TestResult {
    for entry in entries() {
        let (workflow, dir) = load(entry)?;
        assert!(guard(&workflow, entry, &dir), "{} {} {}", entry.workflow, entry.job, entry.step);
    }
    Ok(())
}

#[test]
fn every_key_of_every_excepted_step_is_part_of_its_shape() -> TestResult {
    let mut accepted = Vec::new();
    for entry in entries() {
        let (workflow, dir) = load(entry)?;
        accepted.extend(accepted_mutants(entry, step_mutants(&workflow, entry), &dir));
    }
    assert!(accepted.is_empty(), "{} changed steps keep their exception:\n{:#?}", accepted.len(), &accepted[..accepted.len().min(15)]);
    Ok(())
}

#[test]
fn the_workflow_and_job_around_an_excepted_step_are_part_of_its_shape() -> TestResult {
    let mut accepted = Vec::new();
    for entry in entries() {
        let (workflow, dir) = load(entry)?;
        accepted.extend(accepted_mutants(entry, context_mutants(&workflow, entry), &dir));
    }
    assert!(accepted.is_empty(), "{} changed contexts keep their exception:\n{:#?}", accepted.len(), &accepted[..accepted.len().min(15)]);
    Ok(())
}

#[test]
fn every_step_of_an_excepted_job_is_part_of_its_shape_when_the_exception_covers_the_job() -> TestResult {
    let mut accepted = Vec::new();
    let mut covered = 0;
    for entry in entries().filter(|entry| job_level(entry)) {
        let (workflow, dir) = load(entry)?;
        covered += 1;
        accepted.extend(accepted_mutants(entry, job_mutants(&workflow, entry), &dir));
    }
    assert!(covered >= 7, "{covered}");
    assert!(accepted.is_empty(), "{} changed jobs keep their exception:\n{:#?}", accepted.len(), &accepted[..accepted.len().min(15)]);
    Ok(())
}

fn scan(test: &str, samples: Option<&Path>, repository: Option<&Path>) -> Result<std::process::Output, Box<dyn std::error::Error>> {
    let mut command = Command::new(std::env::current_exe()?);
    command.args(["--exact", test]);
    if let Some(samples) = samples {
        command.env("VELNOR_GOLDEN_SAMPLES_ROOT", samples);
    }
    if let Some(repository) = repository {
        command.env(REPOSITORY_WORKFLOWS_ROOT, repository);
    }
    Ok(command.output()?)
}

fn text(output: &std::process::Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr))
}

fn samples_copy(scratch: &Scratch) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let samples = scratch.0.join("samples");
    let names: BTreeSet<&str> = entries()
        .filter_map(|entry| entry.workflow.split('/').next())
        .filter(|name| *name != "repository")
        .chain(["image-ghcr"])
        .collect();
    for name in names {
        copy(&crate::golden::samples().join(name), &samples.join(name))?;
    }
    Ok(samples)
}

#[test]
fn a_publish_step_with_the_same_name_and_another_body_is_not_excepted() -> TestResult {
    let scratch = Scratch::new("publish")?;
    let samples = samples_copy(&scratch)?;
    let control = scan(SECRET_SCAN, Some(&samples), None)?;
    assert!(control.status.success(), "the unchanged copy must pass first:\n{}", text(&control));
    let entry = entries().find(|entry| entry.workflow == "image-plain/image.yml" && matches!(entry.guard, Guard::ImagePublish)).ok_or("entry")?;
    let file = samples.join("image-plain/expected/.github/workflows/image.yml");
    let mut workflow: Value = crate::yaml_tree::document(&fs::read_to_string(&file)?)?;
    let at = step_position(&workflow, entry).ok_or("publish step")?;
    workflow["jobs"][entry.job]["steps"][at] = json!({"name": entry.step, "run": "cargo build"});
    fs::write(&file, workflow.to_string())?;
    let output = scan(SECRET_SCAN, Some(&samples), None)?;
    let report = text(&output);
    assert!(
        !output.status.success(),
        "the publish step now runs `cargo build` under the same name and the secret scan still accepts it:\n{report}"
    );
    let unlisted = report.split("unlisted violations").nth(1).unwrap_or_default();
    assert!(unlisted.contains(entry.step), "the failure does not name the step:\n{report}");
    Ok(())
}

#[test]
fn the_admin_token_drift_step_is_matched_by_its_full_shape() -> TestResult {
    let scratch = Scratch::new("drift")?;
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.github/workflows");
    let workflows = scratch.0.join("workflows");
    copy(&source, &workflows)?;
    let control = scan(TOKEN_SCAN, None, Some(&workflows))?;
    assert!(control.status.success(), "the unchanged copy must pass first:\n{}", text(&control));
    let file = workflows.join("tag-ruleset-drift.yml");
    let original = fs::read_to_string(&file)?;
    let changed = original.replace("run: node scripts/tag-ruleset-drift.mjs", "run: echo changed-by-probe");
    assert_ne!(original, changed, "the drift step no longer runs node scripts/tag-ruleset-drift.mjs");
    fs::write(&file, changed)?;
    let output = scan(TOKEN_SCAN, None, Some(&workflows))?;
    let report = text(&output);
    assert!(
        !output.status.success(),
        "the admin-read token step now runs `echo changed-by-probe` and the token scan still accepts it:\n{report}"
    );
    assert!(report.contains("Check tag immutability rulesets"), "{report}");
    Ok(())
}
