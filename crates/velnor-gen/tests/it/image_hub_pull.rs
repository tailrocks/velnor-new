// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value;

use crate::facts::TestResult;
use crate::image_runner_gate::repin;
use crate::image_workflow::{SAMPLES, edited, image, jobs, rendered, step_named, steps};

pub(crate) const PULL: &str = "Log in to docker.io to pull";
const BUILDX: &str = "docker/setup-buildx-action";
const LOGIN: &str = "docker/login-action";
pub(crate) const TABLE: &str = "\n[image.docker_hub_pull]\nusername = \"vars.PULL_USERNAME\"\ntoken = \"secrets.PULL_TOKEN\"\nrunner = { labels = [\"ubuntu-26.04-scale-set\"], ephemeral = true }\n";
pub(crate) const BOTH_POOLS: &str = "\n[image.docker_hub_pull]\nusername = \"vars.PULL_USERNAME\"\ntoken = \"secrets.PULL_TOKEN\"\nrunner = { labels = [\"ubuntu-26.04-scale-set\", \"ubuntu-26.04-scale-set-publish\"], ephemeral = true }\n";
const DIRECT_BUILDKIT: &str = "image=moby/buildkit@sha256:baf6138eb8c37644800c7c913fba051e840ebb9ba13eaf92d92ef9a1712d0b4c";
const CHOOSER_RUN: &str = ". \"$VELNOR_EXEC\" image buildkit --mirror mirror.gcr.io --image moby/buildkit@sha256:baf6138eb8c37644800c7c913fba051e840ebb9ba13eaf92d92ef9a1712d0b4c";
const MIRROR_CONFIG: &str = "[registry.\"docker.io\"]\n  mirrors = [\"mirror.gcr.io\"]\n";
const DEFAULT_BRANCH: &str = "github.ref == 'refs/heads/main'";
const READS_THE_TABLE: &str = "0.1.144";
pub(crate) const HUB_ENTRY: &str =
    "host = \"docker.io\"\nrepository = \"acme/plain-svc\"\nusername = \"secrets.DOCKERHUB_USERNAME\"\ntoken = \"secrets.DOCKERHUB_TOKEN\"\n";
pub(crate) const GHCR_ENTRY: &str = "host = \"ghcr.io\"\nrepository = \"acme/plain-svc\"\n";
pub(crate) const GUARD: &str = "${{ env.VELNOR_HUB_PULL_TOKEN != '' }}";
pub(crate) const USER: &str = "${{ vars.PULL_USERNAME }}";
pub(crate) const TOKEN: &str = "${{ secrets.PULL_TOKEN }}";
pub(crate) const PUSH_TOKEN: &str = "${{ secrets.DOCKERHUB_TOKEN }}";

pub(crate) fn generated(change: impl FnOnce(String) -> String) -> Result<Value, Box<dyn std::error::Error>> {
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

pub(crate) fn refusal(change: impl FnOnce(String) -> String) -> Result<String, Box<dyn std::error::Error>> {
    match generated(change) {
        Ok(_) => Err("generation accepted the config".into()),
        Err(error) => Ok(error.to_string()),
    }
}

fn push_only(condition: &str) -> bool {
    !condition.contains("||")
        && condition
            .trim_start_matches("${{ ")
            .trim_end_matches(" }}")
            .split("&&")
            .any(|term| term.trim() == "github.event_name == 'push'")
}

fn requires_skipped_success(condition: &str, skipped: &[&str]) -> bool {
    skipped
        .iter()
        .any(|need| condition.contains(&format!("needs.{need}.result == 'success'")))
}

fn reached_by_a_pull_request(workflow: &Value) -> Result<Vec<(&str, &Value)>, Box<dyn std::error::Error>> {
    let all = jobs(workflow)?;
    let mut skipped: Vec<&str> = Vec::new();
    loop {
        let before = skipped.len();
        for (id, job) in all {
            let skips = match job["if"].as_str() {
                Some(condition) => push_only(condition) || requires_skipped_success(condition, &skipped),
                None => job["needs"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|need| need.as_str().is_some_and(|need| skipped.contains(&need))),
            };
            if skips && !skipped.contains(&id.as_str()) {
                skipped.push(id.as_str());
            }
        }
        if skipped.len() == before {
            break;
        }
    }
    Ok(all
        .into_iter()
        .filter(|(id, _)| !skipped.contains(&id.as_str()))
        .map(|(id, job)| (id.as_str(), job))
        .collect())
}

fn buildx_inputs(job: &Value) -> Option<&Value> {
    position(job, BUILDX).map(|at| &steps(job)[at]["with"])
}

fn chooser_position(job: &Value) -> Option<usize> {
    steps(job).iter().position(|step| {
        step["run"]
            .as_str()
            .is_some_and(|run| run.starts_with(". \"$VELNOR_EXEC\" image buildkit "))
    })
}

fn variants() -> Result<Vec<(&'static str, Value)>, Box<dyn std::error::Error>> {
    let mut found = Vec::new();
    for name in SAMPLES {
        found.push((name, rendered(name)?));
    }
    found.push(("docker.io with the table", with_pull()?));
    found.push((
        "ghcr.io with the table",
        generated(|text| format!("{}{BOTH_POOLS}", text.replace(HUB_ENTRY, GHCR_ENTRY)))?,
    ));
    let mut two = edited("image-workspace", |text| {
        let mut images = text.split("\n[[image]]\n");
        let head = images.next().unwrap_or_default().to_owned();
        images.fold(head, |out, one| format!("{out}\n[[image]]\n{one}{TABLE}"))
    })?;
    repin(&mut two, READS_THE_TABLE)?;
    found.push(("two images with the table", image(&two)?));
    Ok(found)
}

#[test]
fn every_registry_login_comes_before_buildx_pulls_its_image() -> TestResult {
    let mut logged_in = 0;
    for name in SAMPLES {
        for (id, job) in jobs(&rendered(name)?)? {
            let (Some(login), Some(buildx)) = (position(job, LOGIN), position(job, BUILDX)) else {
                continue;
            };
            assert!(login < buildx, "{name} {id}: login {login}, buildx {buildx}");
            logged_in += 1;
        }
    }
    assert!(logged_in > 0);
    Ok(())
}

#[test]
fn no_job_that_a_pull_request_reaches_logs_in_to_a_registry() -> TestResult {
    for (name, workflow) in variants()? {
        let mut building = 0;
        for (id, job) in reached_by_a_pull_request(&workflow)? {
            assert_eq!(position(job, LOGIN), None, "{name} {id}");
            let text = job.to_string();
            for credential in ["PULL_TOKEN", "PULL_USERNAME", "DOCKERHUB_"] {
                assert!(!text.contains(credential), "{name} {id}: {credential}");
            }
            building += usize::from(buildx_inputs(job).is_some());
        }
        assert!(building > 0, "{name}");
    }
    Ok(())
}

#[test]
fn every_build_a_pull_request_reaches_always_gets_the_pinned_buildkit() -> TestResult {
    let mut mirrored = 0;
    let mut direct = 0;
    for (name, workflow) in variants()? {
        let mut building = 0;
        for (id, job) in reached_by_a_pull_request(&workflow)? {
            if let Some(inputs) = buildx_inputs(job) {
                if let Some(at) = chooser_position(job) {
                    let buildx = position(job, BUILDX).ok_or("no Buildx step")?;
                    assert!(at < buildx, "{name} {id}: chooser {at}, Buildx {buildx}");
                    let chooser = &steps(job)[at];
                    assert_eq!(chooser["run"], CHOOSER_RUN, "{name} {id}");
                    let step_id = chooser["id"].as_str().ok_or("chooser has no id")?;
                    assert_eq!(
                        inputs["driver-opts"],
                        format!("image=${{{{ steps.{step_id}.outputs.image }}}}"),
                        "{name} {id}"
                    );
                    assert_eq!(inputs["buildkitd-config-inline"], MIRROR_CONFIG, "{name} {id}");
                    mirrored += 1;
                } else {
                    assert_eq!(inputs["driver-opts"], DIRECT_BUILDKIT, "{name} {id}");
                    assert!(inputs.get("buildkitd-config-inline").is_none(), "{name} {id}");
                    direct += 1;
                }
                building += 1;
            }
        }
        assert!(building > 0, "{name}");
    }
    assert!(mirrored > 0, "no mirrored Buildx step");
    assert!(direct > 0, "no direct Buildx step");
    Ok(())
}

#[test]
fn the_buildkit_mirror_fallback_starts_at_helper_0_1_144() -> TestResult {
    for (pin, mirrored) in [("0.1.143", false), ("0.1.144", true)] {
        let mut view = edited("image-plain", |text| text)?;
        repin(&mut view, pin)?;
        let workflow = image(&view)?;
        let job = &workflow["jobs"]["image-plain-svc-check"];
        let inputs = buildx_inputs(job).ok_or("no Buildx step")?;
        if mirrored {
            let at = chooser_position(job).ok_or("no chooser at 0.1.144")?;
            let buildx = position(job, BUILDX).ok_or("no Buildx step")?;
            assert!(at < buildx, "{pin}: chooser {at}, Buildx {buildx}");
            let chooser = &steps(job)[at];
            assert_eq!(chooser["run"], CHOOSER_RUN, "{pin}");
            let step_id = chooser["id"].as_str().ok_or("chooser has no id")?;
            assert_eq!(
                inputs["driver-opts"],
                format!("image=${{{{ steps.{step_id}.outputs.image }}}}"),
                "{pin}"
            );
            assert_eq!(inputs["buildkitd-config-inline"], MIRROR_CONFIG, "{pin}");
        } else {
            assert_eq!(inputs["driver-opts"], DIRECT_BUILDKIT, "{pin}");
            assert!(inputs.get("buildkitd-config-inline").is_none(), "{pin}");
            assert_eq!(chooser_position(job), None, "{pin}");
        }
    }
    Ok(())
}

#[test]
fn only_the_jobs_a_pull_request_reaches_pull_through_the_mirror() -> TestResult {
    for (name, workflow) in variants()? {
        let reached: Vec<&str> = reached_by_a_pull_request(&workflow)?.into_iter().map(|(id, _)| id).collect();
        let mut building = 0;
        for (id, job) in jobs(&workflow)? {
            if reached.contains(&id.as_str()) {
                continue;
            }
            if let Some(inputs) = buildx_inputs(job) {
                assert_eq!(inputs["driver-opts"], DIRECT_BUILDKIT, "{name} {id}");
                assert!(inputs.get("buildkitd-config-inline").is_none(), "{name} {id}");
                building += 1;
            }
        }
        assert!(building > 0, "{name}");
    }
    Ok(())
}

#[test]
fn the_jobs_that_build_the_default_branch_log_in_with_the_pull_token_alone() -> TestResult {
    let workflow = with_pull()?;
    let mut checked = Vec::new();
    for (id, job) in jobs(&workflow)? {
        if job.get("environment").is_some() || position(job, LOGIN).is_none() {
            continue;
        }
        let login = step_named(job, PULL)?;
        assert_eq!(login["if"], GUARD, "{id}");
        assert_eq!(login["env"]["VELNOR_HUB_PULL_TOKEN"], TOKEN, "{id}");
        assert_eq!(login["with"]["username"], USER, "{id}");
        assert_eq!(login["with"]["password"], TOKEN, "{id}");
        assert!(position(job, LOGIN) < position(job, BUILDX), "{id}");
        assert!(!job.to_string().contains("DOCKERHUB_TOKEN"), "{id}");
        let condition = job["if"].as_str().unwrap_or_default();
        assert!(push_only(condition) && condition.contains(DEFAULT_BRANCH), "{id}: {condition}");
        checked.push(id.as_str());
    }
    assert!(checked.iter().any(|id| id.ends_with("-oci")), "{checked:?}");
    Ok(())
}

#[test]
fn a_job_that_pushes_to_docker_hub_keeps_its_push_login() -> TestResult {
    let mut pushing = 0;
    for (id, job) in jobs(&with_pull()?)? {
        if job.get("environment").is_none() {
            continue;
        }
        assert!(!job.to_string().contains("PULL_TOKEN"), "{id}");
        if id.ends_with("-advance") || id.ends_with("-promote") {
            let login = step_named(job, "Log in to docker.io")?;
            assert_eq!(login["with"]["password"], PUSH_TOKEN, "{id}");
            pushing += 1;
        }
    }
    assert!(pushing > 0);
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
fn a_pinned_image_build_logs_in_with_the_pull_token() -> TestResult {
    let pin = format!(
        "[image.pinned]\nsource_sha = \"{}\"\ncheckout_sha = \"{}\"\ntree_sha = \"{}\"\npull_request = 192\nimage_run = 123\nci_run = 124\nartifact_id = 125\nartifact_sha256 = \"{}\"\nbinary_sha256 = \"{}\"\n\n[[image.registry]]",
        "1".repeat(40),
        "2".repeat(40),
        "3".repeat(40),
        "a".repeat(64),
        "b".repeat(64)
    );
    let workflow = generated(|text| {
        let text = text
            .replace("attestations = false", "attestations = true")
            .replace("[[image.registry]]", &pin);
        format!("{text}{TABLE}")
    })?;
    let job = &workflow["jobs"]["image-plain-svc-pinned-oci"];
    assert!(job.get("environment").is_none());
    let login = step_named(job, PULL)?;
    assert_eq!(login["with"]["password"], TOKEN);
    assert!(position(job, LOGIN) < position(job, BUILDX));
    assert!(!job.to_string().contains("DOCKERHUB_TOKEN"));
    assert!(job["if"].as_str().is_some_and(|condition| push_only(condition) && condition.contains(DEFAULT_BRANCH)));
    Ok(())
}

#[test]
fn an_image_that_pushes_only_to_ghcr_logs_in_to_docker_hub_to_pull() -> TestResult {
    let workflow = generated(|text| format!("{}{BOTH_POOLS}", text.replace(HUB_ENTRY, GHCR_ENTRY)))?;
    for kind in ["oci", "publish", "advance", "promote"] {
        let job = &workflow["jobs"][format!("image-plain-svc-{kind}").as_str()];
        if position(job, BUILDX).is_none() {
            assert_eq!(kind, "publish", "{kind} sets up no Buildx");
            continue;
        }
        step_named(job, PULL)?;
        assert!(position(job, LOGIN) < position(job, BUILDX), "{kind}");
    }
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
