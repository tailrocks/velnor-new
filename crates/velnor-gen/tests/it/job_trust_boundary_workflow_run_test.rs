// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

use crate::facts::TestResult;
use crate::golden::{sample_dirs, samples};
use crate::golden_modes::copy;
use crate::job_trust_boundary_view::{REPOSITORY_WORKFLOWS_ROOT, repository_workflows};

const CHECK: &str = "job_trust_boundary_workflow_run_test::every_workflow_run_target_names_an_existing_workflow";
const PATH_MARKER: &str = "workflow_run.path == '";

struct Group {
    label: String,
    files: Vec<PathBuf>,
}

fn yaml_files(directory: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = fs::read_dir(directory)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "yml" || ext == "yaml"))
        .collect();
    files.sort();
    files
}

fn groups() -> Result<Vec<Group>, Box<dyn std::error::Error>> {
    let mut groups = Vec::new();
    for sample in sample_dirs(&samples())? {
        let mut by_path = std::collections::BTreeMap::new();
        for directory in ["view", "expected"] {
            for file in yaml_files(&sample.join(directory).join(".github/workflows")) {
                by_path.insert(file.file_name().ok_or("file")?.to_owned(), file);
            }
        }
        let files: Vec<PathBuf> = by_path.into_values().collect();
        let label = sample.file_name().ok_or("sample")?.to_string_lossy().into_owned();
        groups.push(Group { label, files });
    }
    groups.push(Group {
        label: "repository".to_owned(),
        files: repository_workflows()?.into_iter().map(|(_, path)| path).collect(),
    });
    Ok(groups)
}

fn strings<'a>(value: &'a Value, found: &mut Vec<&'a str>) {
    match value {
        Value::String(text) => found.push(text),
        Value::Array(items) => items.iter().for_each(|item| strings(item, found)),
        Value::Object(fields) => fields.values().for_each(|item| strings(item, found)),
        _ => {}
    }
}

fn problems(group: &Group) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let mut workflows = Vec::new();
    for file in &group.files {
        let name = file.file_name().ok_or("file")?.to_string_lossy().into_owned();
        workflows.push((name, crate::yaml_tree::document(&fs::read_to_string(file)?)?));
    }
    let names: BTreeSet<&str> = workflows.iter().filter_map(|(_, workflow)| workflow["name"].as_str()).collect();
    let files: BTreeSet<&str> = workflows.iter().map(|(name, _)| name.as_str()).collect();
    let mut found = Vec::new();
    for (file, workflow) in &workflows {
        for target in workflow["on"]["workflow_run"]["workflows"].as_array().into_iter().flatten() {
            let target = target.as_str().unwrap_or_default();
            if !names.contains(target) {
                found.push(format!("{}/{file}: workflow_run waits for {target:?}, which no workflow is named", group.label));
            }
        }
        let mut texts = Vec::new();
        strings(&workflow["jobs"], &mut texts);
        for text in texts {
            for (at, _) in text.match_indices(PATH_MARKER) {
                let rest = &text[at + PATH_MARKER.len()..];
                let path = rest.split('\'').next().unwrap_or_default();
                let target = path.strip_prefix(".github/workflows/").unwrap_or(path);
                if !files.contains(target) {
                    found.push(format!("{}/{file}: workflow_run.path names {path:?}, which is no workflow file", group.label));
                }
            }
        }
    }
    Ok(found)
}

#[test]
fn every_workflow_run_target_names_an_existing_workflow() -> TestResult {
    let mut found = Vec::new();
    for group in groups()? {
        found.extend(problems(&group)?);
    }
    assert!(found.is_empty(), "{found:#?}");
    Ok(())
}

#[test]
fn the_corpus_of_the_workflow_run_check_has_workflow_run_workflows() -> TestResult {
    let mut waiting = 0;
    for group in groups()? {
        for file in &group.files {
            let workflow: Value = crate::yaml_tree::document(&fs::read_to_string(file)?)?;
            waiting += usize::from(!workflow["on"]["workflow_run"].is_null());
        }
    }
    assert!(waiting >= 40, "the corpus has {waiting} workflow_run workflows");
    Ok(())
}

fn child(samples: &Path, repository: Option<&Path>) -> Result<std::process::Output, Box<dyn std::error::Error>> {
    let mut command = Command::new(std::env::current_exe()?);
    command.args(["--exact", CHECK]).env("VELNOR_GOLDEN_SAMPLES_ROOT", samples);
    if let Some(repository) = repository {
        command.env(REPOSITORY_WORKFLOWS_ROOT, repository);
    }
    Ok(command.output()?)
}

#[test]
fn renaming_the_workflow_that_another_one_waits_for_is_reported() -> TestResult {
    let root = std::env::temp_dir().join(format!("velnor-gen-workflow-run-{}", std::process::id()));
    if root.exists() {
        fs::remove_dir_all(&root)?;
    }
    let scratch = root.join("samples");
    copy(&samples().join("release-two-roots"), &scratch.join("release-two-roots"))?;
    let repository = root.join("repository-workflows");
    copy(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.github/workflows"), &repository)?;
    let control = child(&scratch, Some(&repository))?;
    assert!(control.status.success(), "the unchanged copy must pass first:\n{}", String::from_utf8_lossy(&control.stdout));
    let renamed_files = [
        scratch.join("release-two-roots/expected/.github/workflows/ci.yml"),
        scratch.join("release-two-roots/view/.github/workflows/ci.yml"),
    ];
    let originals: Vec<String> = renamed_files.iter().map(fs::read_to_string).collect::<Result<_, _>>()?;
    for (file, text) in renamed_files.iter().zip(&originals) {
        assert!(text.contains("\nname: CI\n"));
        fs::write(file, text.replacen("\nname: CI\n", "\nname: Renamed CI\n", 1))?;
    }
    let renamed = child(&scratch, Some(&repository))?;
    let report = String::from_utf8_lossy(&renamed.stdout).into_owned();
    assert!(!renamed.status.success(), "a workflow_run waiting for a workflow that was renamed passes:\n{report}");
    assert!(report.contains("release-two-roots/release.yml: workflow_run waits for \\\"CI\\\""), "{report}");
    for (file, text) in renamed_files.iter().zip(&originals) {
        fs::write(file, text)?;
    }
    let view = scratch.join("release-two-roots/view/.github/workflows/qualification.yml");
    fs::remove_file(&view)?;
    let missing = child(&scratch, Some(&repository))?;
    let report = String::from_utf8_lossy(&missing.stdout).into_owned();
    assert!(!missing.status.success(), "a workflow_run waiting for a workflow that is gone passes:\n{report}");
    assert!(report.contains("Qualification"), "{report}");
    let workflows = repository.join("ci.yml");
    let repository_ci = fs::read_to_string(&workflows)?;
    assert!(repository_ci.contains("\nname: CI\n"));
    fs::write(&workflows, repository_ci.replacen("\nname: CI\n", "\nname: Renamed CI\n", 1))?;
    fs::write(
        repository.join("rust-cache-trim.yml"),
        "on:\n  workflow_run:\n    workflows:\n      - CI\n",
    )?;
    fs::write(&view, "name: Qualification\n")?;
    let repository_renamed = child(&scratch, Some(&repository))?;
    let report = String::from_utf8_lossy(&repository_renamed.stdout).into_owned();
    assert!(!repository_renamed.status.success(), "the repository's own cache cleanup waits for a workflow that was renamed:\n{report}");
    assert!(report.contains("repository/rust-cache-trim.yml"), "{report}");
    fs::remove_dir_all(&root)?;
    Ok(())
}
