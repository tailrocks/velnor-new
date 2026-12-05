// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::{TestResult, document, repo};
use crate::golden::{sample_dirs, samples};

fn token_names_in_arguments(command: &str) -> Vec<String> {
    command
        .lines()
        .flat_map(|line| {
            let arguments = line.split("<<<").next().unwrap_or(line);
            arguments
                .match_indices('$')
                .filter_map(|(at, _)| {
                    let rest = &arguments[at + 1..];
                    let rest = rest.strip_prefix('{').unwrap_or(rest);
                    let name: String = rest
                        .chars()
                        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                        .collect();
                    name.ends_with("TOKEN").then_some(name)
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

fn run_texts(value: &Value, found: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            for (key, inner) in map {
                match (key.as_str(), inner) {
                    ("run", Value::String(run)) => found.push(run.clone()),
                    _ => run_texts(inner, found),
                }
            }
        }
        Value::Array(items) => items.iter().for_each(|item| run_texts(item, found)),
        _ => {}
    }
}

fn files_with(directory: &Path, extension: &str) -> Result<Vec<PathBuf>, Box<dyn Error>> {
    let Ok(entries) = fs::read_dir(directory) else {
        return Ok(Vec::new());
    };
    let mut files = Vec::new();
    for entry in entries {
        let path = entry?.path();
        if path.extension().is_some_and(|found| found == extension) {
            files.push(path);
        }
    }
    files.sort();
    Ok(files)
}

#[test]
fn no_workflow_and_no_qualification_script_puts_a_token_in_a_command_argument() -> TestResult {
    let mut directories = vec![repo(".github/workflows")];
    for sample in sample_dirs(&samples())? {
        directories.push(sample.join("expected/.github/workflows"));
        directories.push(sample.join("view/.github/workflows"));
    }
    let mut commands: Vec<(PathBuf, String)> = Vec::new();
    for directory in &directories {
        for file in files_with(directory, "yml")? {
            let mut runs = Vec::new();
            run_texts(&document(&fs::read_to_string(&file)?)?, &mut runs);
            commands.extend(runs.into_iter().map(|run| (file.clone(), run)));
        }
    }
    for script in files_with(&repo("qualification"), "sh")? {
        commands.push((script.clone(), fs::read_to_string(&script)?));
    }
    assert_ne!(commands.len(), 0);
    let leaks: Vec<String> = commands
        .iter()
        .flat_map(|(origin, command)| {
            token_names_in_arguments(command)
                .into_iter()
                .map(move |name| format!("{}: {name}", origin.display()))
        })
        .collect();
    assert!(leaks.is_empty(), "{}", leaks.join("\n"));
    for (origin, command) in &commands {
        if command.contains("Authorization") {
            assert!(command.contains("--header @-"), "{}", origin.display());
        }
    }
    Ok(())
}
