// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;

use serde_json::{Value, json};

use crate::facts::TestResult;
use crate::job_trust_boundary_exceptions::{Exception, entries, guard};
use crate::job_trust_boundary_probe::{golden, insert, insert_after, position, step};
use crate::job_trust_boundary_scan::{ENV_SCAN, SECRET_SCAN, Scratch, TOKEN_SCAN, WRITE_SCAN, fails_naming, golden_path, passes, samples_copy, scan, write_json};

const QUALIFICATION: &str = "qualification.yml";
const CHECKOUT_PIN: &str = "actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1";

fn pinned_checkout() -> Value {
    json!({"name": "Check out", "uses": CHECKOUT_PIN, "with": {"fetch-depth": 1, "persist-credentials": false}})
}

fn load(entry: &Exception) -> Result<(Value, std::path::PathBuf), Box<dyn std::error::Error>> {
    let (dir, file) = crate::job_trust_boundary_view::workflow_location(entry.workflow).ok_or("workflow")?;
    Ok((crate::yaml_tree::document(&fs::read_to_string(dir.join(file))?)?, dir))
}

fn every_scan_passes(samples: &std::path::Path, label: &str) -> TestResult {
    for test in [TOKEN_SCAN, SECRET_SCAN, WRITE_SCAN, ENV_SCAN] {
        passes(&format!("{label} {test}"), &scan(test, Some(samples), None)?);
    }
    Ok(())
}

#[test]
fn code_inserted_before_the_token_step_of_an_excepted_job_fails_the_token_and_write_scans() -> TestResult {
    let scratch = Scratch::new("whole-job-insert")?;
    let samples = samples_copy(&scratch, &[])?;
    every_scan_passes(&samples, "the unchanged copy")?;
    let file = golden_path(&samples, "qualification", QUALIFICATION);
    let mut workflow = golden("qualification", QUALIFICATION)?;
    let anchor = "Cancel the run mid-step";
    let at = position(&workflow, "cancel-service-hosted", anchor)?;
    insert(&mut workflow, "cancel-service-hosted", at, json!({"name": "Run anything", "run": "bash ./scripts/anything.sh"}))?;
    insert(&mut workflow, "cancel-service-hosted", 0, pinned_checkout())?;
    insert(&mut workflow, "cancel-service-hosted", at + 2, json!({"name": "Local action", "uses": "./.github/actions/anything"}))?;
    write_json(&file, &workflow, None)?;
    fails_naming("code before the token step: token scan", &scan(TOKEN_SCAN, Some(&samples), None)?, &["qualification/qualification.yml", "cancel-service-hosted"]);
    fails_naming("code before the token step: write scan", &scan(WRITE_SCAN, Some(&samples), None)?, &["qualification/qualification.yml", "cancel-service-hosted"]);
    Ok(())
}

fn mutants(workflow: &Value, job: &str) -> Vec<(String, Value)> {
    if !workflow["jobs"][job]["steps"].is_array() {
        return Vec::new();
    }
    let count = workflow["jobs"][job]["steps"].as_array().map_or(0, Vec::len);
    let mut found = Vec::new();
    let edit = |label: String, change: &dyn Fn(&mut Vec<Value>)| {
        let mut mutant = workflow.clone();
        if let Some(steps) = mutant["jobs"][job]["steps"].as_array_mut() {
            change(steps);
        }
        (label, mutant)
    };
    for at in 0..=count {
        found.push(edit(format!("a pinned checkout at {at}"), &|steps| steps.insert(at.min(steps.len()), pinned_checkout())));
        found.push(edit(format!("an echo at {at}"), &|steps| steps.insert(at.min(steps.len()), json!({"name": "echo", "run": "echo hello"}))));
    }
    for at in 0..count {
        found.push(edit(format!("step {at} deleted"), &|steps| {
            steps.remove(at);
        }));
        found.push(edit(format!("step {at} duplicated"), &|steps| {
            let copy = steps[at].clone();
            steps.insert(at, copy);
        }));
        if at + 1 < count {
            found.push(edit(format!("steps {at} and {} swapped", at + 1), &|steps| steps.swap(at, at + 1)));
        }
    }
    found
}

#[test]
fn no_change_to_the_steps_of_an_excepted_job_keeps_its_exception() -> TestResult {
    let mut accepted = Vec::new();
    let mut tried = 0;
    for entry in entries() {
        let (workflow, dir) = load(entry)?;
        for (label, mutant) in mutants(&workflow, entry.job) {
            tried += 1;
            if guard(&mutant, entry, &dir) {
                accepted.push(format!("{} / {}: {label}", entry.workflow, entry.job));
            }
        }
    }
    assert!(tried > 100, "{tried}");
    assert!(accepted.is_empty(), "{} of {tried} changed jobs keep their exception:\n{:#?}", accepted.len(), &accepted[..accepted.len().min(15)]);
    Ok(())
}

#[test]
fn a_change_outside_the_job_header_of_one_copy_withdraws_the_exception_of_that_copy_only() -> TestResult {
    let scratch = Scratch::new("whole-job-header")?;
    let samples = samples_copy(&scratch, &[])?;
    every_scan_passes(&samples, "the unchanged trio")?;
    let file = golden_path(&samples, "velnor-new", QUALIFICATION);
    let mut workflow = golden("velnor-new", QUALIFICATION)?;
    workflow["name"] = json!("Qualification changed");
    write_json(&file, &workflow, None)?;
    let output = scan(TOKEN_SCAN, Some(&samples), None)?;
    fails_naming("a renamed workflow in one copy", &output, &["velnor-new/qualification.yml"]);
    let report = crate::job_trust_boundary_scan::text(&output);
    let unlisted = report.split("listed exceptions that no longer occur").next().unwrap_or_default();
    assert!(!unlisted.contains("qualification/qualification.yml: cancel"), "the other copy keeps its exception:\n{report}");
    Ok(())
}

const REFUSAL: &str = "Refuse a release-plz config that runs commands, changes the tag patterns or the branch prefixes or names another registry";

fn release_pr_with(probe: Option<Value>, before_refusal: bool) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let mut workflow = golden("release-bin", "release.yml")?;
    let refusal = REFUSAL;
    if let Some(probe) = probe {
        if before_refusal {
            let at = position(&workflow, "release-pr", refusal)?;
            insert(&mut workflow, "release-pr", at, probe)?;
        } else {
            insert_after(&mut workflow, "release-pr", refusal, probe)?;
        }
    }
    let text = workflow.to_string();
    Ok(crate::job_trust_boundary_location::in_workflow("release-bin/release.yml", || crate::job_trust_boundary::secret_job_violations(&text))?.into_iter().filter(|line| line.starts_with("release-pr: ")).collect())
}

#[test]
fn a_step_that_may_rewrite_the_checkout_after_the_release_plz_refusal_withdraws_the_refusal() -> TestResult {
    let release_plz = "release-pr: references a secret and runs repository code in \"Open the release pull request of the repository root\"";
    assert_eq!(release_pr_with(None, false)?, Vec::<String>::new(), "control: the golden");
    let checkout = json!({"name": "Check out again", "uses": CHECKOUT_PIN, "with": {"ref": "${{ github.sha }}", "persist-credentials": false}});
    assert_eq!(release_pr_with(Some(checkout.clone()), true)?, Vec::<String>::new(), "control: a checkout before the refusal");
    let mint = golden("release-bin", "release.yml")?["jobs"]["release-pr"]["steps"][position(&golden("release-bin", "release.yml")?, "release-pr", REFUSAL)? + 1].clone();
    assert_eq!(release_pr_with(Some(mint), false)?, Vec::<String>::new(), "control: a second mint step (velnor-ci app-token) keeps the refusal");
    for (label, probe) in [
        ("a checkout", checkout),
        ("an artifact download into the workspace", json!({"name": "Download", "uses": "actions/download-artifact@9000827ccba6bdab643e8b6fd33ac0654aef8333", "with": {"name": "x", "path": "."}})),
        ("an extraction into the workspace", json!({"name": "Extract", "run": "tar --extract --file \"$RUNNER_TEMP/x.tar\" --directory ."})),
    ] {
        let found = release_pr_with(Some(probe), false)?;
        assert!(found.iter().any(|line| line == release_plz), "{label} after the refusal must make release-plz a violation: {found:?}");
    }
    assert!(step(&golden("release-bin", "release.yml")?, "release-pr", "Create the release App token").is_ok());
    Ok(())
}

#[test]
fn the_secret_exceptions_withdraw_when_the_job_changes_in_a_way_that_could_expose_the_key() -> TestResult {
    let scratch = Scratch::new("whole-job-secret")?;
    let samples = samples_copy(&scratch, &[])?;
    passes("the unchanged copy", &scan(SECRET_SCAN, Some(&samples), None)?);
    for (label, file, job, anchor) in [
        ("ci.yml rust", "ci.yml", "rust", "Install tools"),
        ("image.yml build", "image.yml", "image-cluster-svc-build", "Install tools"),
    ] {
        let path = golden_path(&samples, "image-ghcr", file);
        let original = golden("image-ghcr", file)?;
        let fetch = "Fetch the dependencies, then drop the token";
        let mut moved = original.clone();
        let fetch_step = moved["jobs"][job]["steps"].as_array_mut().ok_or("steps")?.remove(position(&original, job, fetch)?);
        insert_after(&mut moved, job, anchor, fetch_step)?;
        let mut leaked = original.clone();
        leaked["jobs"][job]["env"]["LEAK"] = json!("${{ secrets.VELNOR_DEPS_APP_PRIVATE_KEY }}");
        for (what, mutant) in [("the fetch moved after Install tools", moved), ("a job-level secret", leaked)] {
            write_json(&path, &mutant, None)?;
            let output = scan(SECRET_SCAN, Some(&samples), None)?;
            fails_naming(&format!("{label}: {what}"), &output, &["image-ghcr", job]);
        }
        write_json(&path, &original, None)?;
    }
    Ok(())
}
