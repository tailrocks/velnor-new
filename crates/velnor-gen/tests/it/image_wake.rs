// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};
use velnor_gen::expected_files;
use velnor_model::{RepoPath, RepoView};
use velnor_rust::LOCK_PATH;

use crate::facts::TestResult;
use crate::image_workflow::{image, jobs, sample, steps};
use crate::yaml_tree::document;

const WAKE: &str = ".github/workflows/image-wake.yml";
const SAMPLES: [&str; 3] = ["image-plain", "image-workspace", "image-private-handoff"];

fn woken_view(name: &str) -> Result<RepoView, Box<dyn std::error::Error>> {
    let mut view = sample(name)?;
    let lock = String::from_utf8(view.files.remove(&LOCK_PATH).ok_or("no lock")?)?;
    assert!(lock.contains("0.1.132"), "{name}");
    view.files.insert(
        LOCK_PATH,
        lock.replacen("0.1.132", "0.1.140", 1).into_bytes(),
    );
    Ok(view)
}

fn wake(name: &str) -> Result<Value, Box<dyn std::error::Error>> {
    let mut files = expected_files(&woken_view(name)?)?;
    let text = files
        .remove(&RepoPath::new(WAKE)?)
        .ok_or("no wake workflow")?;
    Ok(document(&text)?)
}

fn condition(job: &Value) -> &str {
    job["if"].as_str().unwrap_or_default()
}

#[test]
fn the_waker_runs_only_for_a_green_push_run_of_the_default_branch_of_this_repository()
-> TestResult {
    for name in SAMPLES {
        let workflow = wake(name)?;
        assert_eq!(
            workflow["on"],
            json!({"workflow_run": {"workflows": ["CI"], "types": ["completed"], "branches": ["main"]}}),
            "{name}"
        );
        let job = &workflow["jobs"]["image-wake"];
        for part in [
            "github.event.workflow_run.conclusion == 'success'",
            "github.event.workflow_run.event == 'push'",
            "github.event.workflow_run.head_branch == 'main'",
            "github.event.workflow_run.head_repository.id == github.event.repository.id",
        ] {
            assert!(condition(job).contains(part), "{name}: {part}");
        }
        assert!(!condition(job).contains("||"), "{name}");
    }
    Ok(())
}

#[test]
fn the_waker_may_only_restart_runs_and_reads_no_secret_no_checkout_and_no_event_text()
-> TestResult {
    for name in SAMPLES {
        let workflow = wake(name)?;
        assert_eq!(workflow["permissions"], json!({}), "{name}");
        assert_eq!(workflow["jobs"].as_object().map(serde_json::Map::len), Some(1));
        let job = &workflow["jobs"]["image-wake"];
        assert_eq!(job["permissions"], json!({"actions": "write"}), "{name}");
        assert!(job.get("environment").is_none(), "{name}");
        let text = serde_json::to_string(&workflow)?;
        assert!(!text.contains("secrets."), "{name}");
        assert!(!text.contains("actions/checkout"), "{name}");
        for step in steps(job) {
            let run = step["run"].as_str().unwrap_or_default();
            assert!(!run.contains("${{"), "{name}: {run}");
        }
    }
    Ok(())
}

#[test]
fn the_gate_asks_once_after_the_builds_and_publish_needs_its_yes() -> TestResult {
    for name in SAMPLES {
        let workflow = image(&woken_view(name)?)?;
        let all = jobs(&workflow)?;
        let gate = &all["image-gate"];
        let needs = gate["needs"].as_array().ok_or("no needs")?;
        for id in all.keys().filter(|id| id.ends_with("-build") || id.ends_with("-oci")) {
            assert!(needs.contains(&json!(id)), "{name}: {id}");
        }
        let text = serde_json::to_string(gate)?;
        assert!(text.contains("--wait-seconds=0"), "{name}");
        assert!(!text.contains("--only=tip"), "{name}");
        assert!(condition(gate).contains("!cancelled()"), "{name}");
        for (id, job) in all {
            if id.ends_with("-publish") {
                assert!(
                    condition(job).contains("needs.image-gate.outputs.ready == 'true'"),
                    "{name}: {id}"
                );
                let oci = id.replace("-publish", "-oci");
                assert!(
                    condition(job).contains(&format!("needs.{oci}.result == 'success'")),
                    "{name}: {id}"
                );
            }
        }
    }
    Ok(())
}

#[test]
fn every_commit_keeps_its_run_and_its_image_when_main_has_moved_on() -> TestResult {
    for name in SAMPLES {
        let workflow = image(&woken_view(name)?)?;
        let group = workflow["concurrency"]["group"].as_str().ok_or("no group")?;
        assert!(
            group.contains("format('push-{0}-{1}', github.ref, github.sha)"),
            "{name}: {group}"
        );
        let cancel = workflow["concurrency"]["cancel-in-progress"]
            .as_str()
            .ok_or("no cancel")?;
        assert!(!cancel.contains("push"), "{name}: {cancel}");
        let text = serde_json::to_string(&workflow)?;
        assert!(!text.contains("--only=tip"), "{name}");
        assert!(!text.contains("outputs.live"), "{name}");
    }
    Ok(())
}

#[test]
fn no_job_of_the_image_workflow_gains_a_permission() -> TestResult {
    for name in SAMPLES {
        let before = image(&sample(name)?)?;
        let after = image(&woken_view(name)?)?;
        for (id, job) in jobs(&after)? {
            assert_eq!(job["permissions"], before["jobs"][id]["permissions"], "{name}: {id}");
        }
    }
    Ok(())
}
