// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use velnor_model::{JobId, RepoPath, VerdictSpec};
use velnor_rust::{Need, decide};

use crate::facts::TestResult;
use crate::pipeline::{HELPER_LOCK, view, workflow};

const MISE: &str = "[wrappers.cargo]\ncommand = \"mbx\"\nenv = { MBX_CARGO_SHIM_MODE = \"1\" }\n\n[tools]\nrust = { version = \"1.99.1\", mr_boxington = true }\nmr-boxington = \"v1.30.0\"\n\"aqua:nextest-rs/nextest/cargo-nextest\" = \"0.9.151\"\ncargo-deny = \"0.18.4\"\ncargo-machete = \"0.9.1\"\n";

fn rendered() -> Result<String, Box<dyn std::error::Error>> {
    let mut view = view(&["Cargo.toml"], None)?;
    for (path, bytes) in [
        ("deny.toml", Vec::new()),
        ("mise.toml", MISE.as_bytes().to_vec()),
        (
            ".velnor/rust-ci.lock",
            String::from_utf8(HELPER_LOCK.to_vec())?.into_bytes(),
        ),
    ] {
        let path = RepoPath::new(path)?;
        view.tracked_paths.insert(path.clone());
        view.files.insert(path, bytes);
    }
    workflow(&view)
}

fn job<'a>(text: &'a str, id: &str) -> Result<&'a str, String> {
    let start = text
        .find(&format!("\n  {id}:\n"))
        .ok_or(format!("no job {id}"))?;
    let rest = &text[start + 1..];
    Ok(rest
        .match_indices("\n  ")
        .find(|(at, _)| rest[at + 3..].chars().next().is_some_and(|c| c != ' '))
        .map_or(rest, |(at, _)| &rest[..at]))
}

fn exported(text: &str, id: &str) -> Result<Vec<String>, String> {
    Ok(job(text, id)?
        .lines()
        .skip_while(|line| *line != "    outputs:")
        .skip(1)
        .take_while(|line| line.starts_with("      "))
        .filter_map(|line| line.trim().split_once(':').map(|(key, _)| key.to_owned()))
        .collect())
}

fn spec(text: &str) -> Result<VerdictSpec, String> {
    let line = text
        .split("GATE_SPEC: '")
        .nth(1)
        .and_then(|rest| rest.split('\'').next())
        .ok_or("no gate spec")?;
    let words: Vec<&str> = line.split(' ').collect();
    let after = |flag: &str| -> Vec<String> {
        words
            .windows(2)
            .filter(|pair| pair[0] == flag)
            .map(|pair| pair[1].to_owned())
            .collect()
    };
    let plan = after("--plan").pop().ok_or("no plan")?;
    VerdictSpec::parse(&plan, &after("--job"), &after("--tests"))
}

fn verdict(text: &str, rust: &str) -> Result<(bool, String), Box<dyn std::error::Error>> {
    let spec = spec(text)?;
    let outputs: BTreeMap<String, String> = exported(text, "rust")?
        .into_iter()
        .filter_map(|key| {
            let value = if key.ends_with("_tests") {
                "run"
            } else {
                return None;
            };
            Some((key, value.to_owned()))
        })
        .chain([
            ("tests_run".to_owned(), "3".to_owned()),
            ("tests_listed".to_owned(), "3".to_owned()),
            ("tests_by_package".to_owned(), "pkg=3/3".to_owned()),
        ])
        .collect();
    let mut needs = BTreeMap::new();
    needs.insert(
        JobId::new("rust")?,
        Need {
            result: Some(rust.to_owned()),
            outputs,
        },
    );
    let verdict = decide(&spec, &needs, Some("pull_request"));
    Ok((verdict.passed, verdict.table()))
}

#[test]
fn one_job_with_policy_enabled_runs_the_policy_in_the_rust_job_and_the_gate_waits_for_it_alone()
-> TestResult {
    let text = rendered()?;
    assert!(!text.contains("\n  policy:\n"), "{text}");
    assert!(
        spec(&text)?
            .jobs
            .iter()
            .all(|job| job.id.to_string() == "rust")
    );
    let required = crate::yaml_tree::document(&text)?["jobs"]["required"]["needs"].clone();
    assert_eq!(required, serde_json::json!(["rust"]), "{text}");
    let rust = job(&text, "rust")?;
    assert!(rust.contains("cargo-deny"), "{rust}");
    assert!(rust.contains("cargo machete"), "{rust}");
    let (green, table) = verdict(&text, "success")?;
    assert!(green, "{table}");
    for result in ["failure", "skipped", "cancelled"] {
        let (green, table) = verdict(&text, result)?;
        assert!(!green, "{result}: {table}");
    }
    Ok(())
}
