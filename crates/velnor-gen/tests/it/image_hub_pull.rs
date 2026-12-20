// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value;

use crate::facts::TestResult;
use crate::image_runner_gate::repin;
use crate::image_workflow::{SAMPLES, edited, image, jobs, rendered, step_named, steps};

const PULL: &str = "Log in to docker.io to pull";
const BUILDX: &str = "docker/setup-buildx-action";
const LOGIN: &str = "docker/login-action";
const TABLE: &str = "\n[image.docker_hub_pull]\nusername = \"vars.PULL_USERNAME\"\ntoken = \"secrets.PULL_TOKEN\"\n";
const READS_THE_TABLE: &str = "0.1.139";
const HUB_ENTRY: &str = "host = \"docker.io\"\nrepository = \"acme/plain-svc\"\nusername = \"secrets.DOCKERHUB_USERNAME\"\ntoken = \"secrets.DOCKERHUB_TOKEN\"\n";
const GHCR_ENTRY: &str = "host = \"ghcr.io\"\nrepository = \"acme/plain-svc\"\n";

fn generated(change: impl FnOnce(String) -> String) -> Result<Value, Box<dyn std::error::Error>> {
    let mut view = edited("image-plain", change)?;
    repin(&mut view, READS_THE_TABLE)?;
    image(&view)
}

fn with_pull() -> Result<Value, Box<dyn std::error::Error>> {
    generated(|text| format!("{text}{TABLE}"))
}

fn position(job: &Value, action: &str) -> Option<usize> {
    steps(job).iter().position(|step| {
        step["uses"]
            .as_str()
            .is_some_and(|uses| uses.starts_with(action))
    })
}

fn refusal(change: impl FnOnce(String) -> String) -> Result<String, Box<dyn std::error::Error>> {
    match generated(change) {
        Ok(_) => Err("generation accepted the config".into()),
        Err(error) => Ok(error.to_string()),
    }
}

#[test]
fn every_registry_login_comes_before_buildx_pulls_its_image() -> TestResult {
    let mut logged_in = 0;
    for name in SAMPLES {
        for (id, job) in jobs(&rendered(name)?)? {
            let (Some(login), Some(buildx)) = (position(job, LOGIN), position(job, BUILDX)) else {
                continue;
            };
            assert!(
                login < buildx,
                "{name} {id}: login {login}, buildx {buildx}"
            );
            logged_in += 1;
        }
    }
    assert!(logged_in > 0);
    Ok(())
}

#[test]
fn the_jobs_that_only_build_log_in_with_the_pull_token_alone() -> TestResult {
    let workflow = with_pull()?;
    let mut checked = Vec::new();
    for (id, job) in jobs(&workflow)? {
        if job.get("environment").is_some() || position(job, BUILDX).is_none() {
            continue;
        }
        let login = step_named(job, PULL)?;
        assert_eq!(
            login["if"], "${{ env.VELNOR_HUB_PULL_TOKEN != '' }}",
            "{id}"
        );
        assert_eq!(
            login["env"]["VELNOR_HUB_PULL_TOKEN"], "${{ secrets.PULL_TOKEN }}",
            "{id}"
        );
        assert_eq!(
            login["with"]["username"], "${{ vars.PULL_USERNAME }}",
            "{id}"
        );
        assert_eq!(
            login["with"]["password"], "${{ secrets.PULL_TOKEN }}",
            "{id}"
        );
        assert!(position(job, LOGIN) < position(job, BUILDX), "{id}");
        assert!(!job.to_string().contains("DOCKERHUB_TOKEN"), "{id}");
        checked.push(id.as_str());
    }
    assert!(
        checked.iter().any(|id| id.ends_with("-check")),
        "{checked:?}"
    );
    Ok(())
}

#[test]
fn a_job_that_pushes_to_docker_hub_keeps_its_push_login() -> TestResult {
    for (id, job) in jobs(&with_pull()?)? {
        if job.get("environment").is_some() {
            assert!(!job.to_string().contains("PULL_TOKEN"), "{id}");
        }
    }
    Ok(())
}

#[test]
fn without_a_pull_credential_the_jobs_that_only_build_hold_none() -> TestResult {
    for name in SAMPLES {
        for (id, job) in jobs(&rendered(name)?)? {
            if job.get("environment").is_none() {
                assert_eq!(position(job, LOGIN), None, "{name} {id}");
            }
        }
    }
    Ok(())
}

#[test]
fn a_push_token_is_refused_as_the_pull_token() -> TestResult {
    for token in ["secrets.DOCKERHUB_TOKEN", "secrets.dockerhub_token"] {
        let table = TABLE.replace("secrets.PULL_TOKEN", token);
        let message = refusal(|text| format!("{text}{table}"))?;
        assert!(
            message.contains("image.docker_hub_pull.token"),
            "{token}: {message}"
        );
    }
    Ok(())
}

#[test]
fn a_pull_token_that_is_not_a_secret_is_refused() -> TestResult {
    let table = TABLE.replace("secrets.PULL_TOKEN", "vars.PULL_TOKEN");
    let message = refusal(|text| format!("{text}{table}"))?;
    assert!(message.contains("image.docker_hub_pull.token"), "{message}");
    Ok(())
}

#[test]
fn an_image_that_pushes_only_to_ghcr_logs_in_to_docker_hub_to_pull() -> TestResult {
    let workflow = generated(|text| format!("{}{TABLE}", text.replace(HUB_ENTRY, GHCR_ENTRY)))?;
    let mut credentialed = 0;
    for (id, job) in jobs(&workflow)? {
        if position(job, BUILDX).is_none() {
            continue;
        }
        step_named(job, PULL)?;
        assert!(position(job, LOGIN) < position(job, BUILDX), "{id}");
        credentialed += usize::from(job.get("environment").is_some());
    }
    assert!(credentialed > 0);
    Ok(())
}

#[test]
fn a_pin_that_cannot_read_the_pull_table_is_refused() -> TestResult {
    let view = edited("image-plain", |text| format!("{text}{TABLE}"))?;
    let Err(error) = image(&view) else {
        return Err("generation accepted the table".into());
    };
    assert!(error.to_string().contains("docker_hub_pull"), "{error}");
    Ok(())
}
