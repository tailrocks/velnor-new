// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::{Component, Path};

use serde_json::{Value, json};

use crate::job_trust_boundary_helpers::is_docker_build_action;

pub(crate) fn qualification_guard(workflow: &Value, job: &Value, job_id: &str) -> bool {
    let Some(triggers) = workflow["on"].as_object() else {
        return false;
    };
    let expected = match job_id {
        "oidc-hosted" | "oidc-scale-set" => json!({"contents": "read", "id-token": "write"}),
        "cancel-service-hosted" | "cancel-service-scale-set" => {
            json!({"actions": "write", "contents": "read"})
        }
        "cancel-service-check"
        | "stable-sources-producer-linux"
        | "stable-sources-linux-warm"
        | "stable-sources-linux-cold" => json!({"actions": "read", "contents": "read"}),
        _ => return false,
    };
    triggers.len() == 1
        && triggers.contains_key("workflow_dispatch")
        && job["permissions"] == expected
}

fn writes_provenance(permissions: &Value) -> Option<bool> {
    if permissions == "read-all" {
        return Some(false);
    }
    if permissions == "write-all" {
        return Some(true);
    }
    let permissions = permissions.as_object()?;
    Some(["id-token", "attestations"].iter().any(|scope| {
        permissions
            .get(*scope)
            .is_some_and(|value| value == "write")
    }))
}

pub(crate) fn build_assets_guard(job: &Value, workflows: &Path) -> bool {
    if !job["secrets"].is_null()
        || job["with"] != json!({"dry_run": false, "version": "${{ github.sha }}"})
    {
        return false;
    }
    let Some(file) = job["uses"]
        .as_str()
        .and_then(|path| path.strip_prefix("./.github/workflows/"))
    else {
        return false;
    };
    let path = Path::new(file);
    if !matches!(
        path.components().collect::<Vec<_>>().as_slice(),
        [Component::Normal(_)]
    ) || !matches!(
        path.extension().and_then(|ext| ext.to_str()),
        Some("yml" | "yaml")
    ) {
        return false;
    }
    let Ok(contents) = fs::read_to_string(workflows.join(path)) else {
        return false;
    };
    let Ok(workflow) = crate::yaml_tree::document(&contents) else {
        return false;
    };
    let Some(jobs) = workflow["jobs"].as_object() else {
        return false;
    };
    let Some(attest) = jobs.get("attest") else {
        return false;
    };
    if attest["permissions"]["id-token"] != "write"
        || attest["permissions"]["attestations"] != "write"
    {
        return false;
    }
    jobs.iter().all(|(name, job)| {
        if name == "attest" {
            return true;
        }
        let permissions = if job["permissions"].is_null() {
            &workflow["permissions"]
        } else {
            &job["permissions"]
        };
        writes_provenance(permissions) == Some(false)
    })
}

// The inputs the generator emits on the publish step, checked against the
// samples by the exact-inputs test. `file` is not value-pinned: the samples use
// per-service Dockerfile paths, and the build runs the reviewed checkout anyway.
const IMAGE_PUBLISH_INPUTS: [&str; 8] = [
    "context",
    "file",
    "labels",
    "platforms",
    "provenance",
    "push",
    "sbom",
    "tags",
];

// The generated buildx setup step is the only setup configuration the publish
// job may carry.
const SETUP_BUILDX_DRIVER_OPTS: &str =
    "image=moby/buildkit@sha256:baf6138eb8c37644800c7c913fba051e840ebb9ba13eaf92d92ef9a1712d0b4c";

pub(crate) fn image_publish_guard(step: &Value) -> bool {
    if !is_docker_build_action(step) || step.get("env").is_some() {
        return false;
    }
    let Some(with) = step["with"].as_object() else {
        return false;
    };
    with.get("context") == Some(&json!("."))
        && with
            .keys()
            .all(|key| IMAGE_PUBLISH_INPUTS.contains(&key.as_str()))
}

pub(crate) fn image_publish_job_is_clean(job: &Value, workflow: &Value) -> bool {
    let sets_docker_env = |scope: &Value| {
        ["DOCKER_CONTEXT", "BUILDX_BUILDER"]
            .iter()
            .any(|key| !scope["env"][*key].is_null())
    };
    let steps = job["steps"].as_array().map_or(&[][..], Vec::as_slice);
    if sets_docker_env(workflow) || sets_docker_env(job) || steps.iter().any(sets_docker_env) {
        return false;
    }
    steps
        .iter()
        .filter(|step| {
            step["uses"]
                .as_str()
                .is_some_and(|uses| uses.starts_with("docker/setup-buildx-action@"))
        })
        .all(|step| {
            step.get("env").is_none()
                && step["with"] == json!({"driver-opts": SETUP_BUILDX_DRIVER_OPTS})
        })
}

pub(crate) fn tools_operation_guard(step: &Value) -> bool {
    step["run"] == ". \"$VELNOR_EXEC\" cache check --success \"$CACHE_OK\""
        && step["env"]
            == json!({
                "CACHE_OK": "${{ steps.toolslocalsave.outcome != 'failure' && steps.save_tools.outcome != 'failure' }}"
            })
}

pub(crate) fn ruleset_operation_guard(step: &Value, job: &Value, workflow: &Value) -> bool {
    step["run"] == "node scripts/tag-ruleset-drift.mjs"
        && step["if"].is_null()
        && step.get("working-directory").is_none()
        && job["defaults"]["run"].get("working-directory").is_none()
        && workflow["defaults"]["run"].get("working-directory").is_none()
        && job["env"].is_null()
        && workflow["env"].is_null()
        && step["env"]
            == json!({
                "GITHUB_REPOSITORY": "${{ github.repository }}",
                "TAG_RULESET_ADMIN_READ_TOKEN": "${{ secrets.TAG_RULESET_ADMIN_READ_TOKEN }}"
            })
}
