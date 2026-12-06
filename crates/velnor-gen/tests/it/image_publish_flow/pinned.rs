// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::RepoPath;

use crate::facts::TestResult;
use crate::image_workflow::{CONFIG, edited, image, rendered, step_named, steps};
use serde_json::Value;

fn assert_private_guard(job: &Value, upload_name: &str) -> TestResult {
    let guard = steps(job)
        .into_iter()
        .find(|step| {
            step["name"] == "Refuse to stage private-source binaries in a public repository"
        })
        .ok_or("no private visibility guard")?;
    assert_eq!(
        guard["if"],
        "${{ github.event.repository.visibility != 'private' }}"
    );
    assert_eq!(guard["run"], "false");
    let job_steps = steps(job);
    let guard_at = job_steps
        .iter()
        .position(|step| step["name"] == guard["name"])
        .ok_or("no guard")?;
    let fetch_at = job_steps
        .iter()
        .position(|step| step["name"] == "Verify the pinned reviewed artifact")
        .ok_or("no verifier")?;
    let upload_at = job_steps
        .iter()
        .position(|step| step["name"] == upload_name)
        .ok_or("no upload")?;
    assert!(guard_at < fetch_at && fetch_at < upload_at);
    Ok(())
}

#[test]
fn pinned_publication_uses_only_reviewed_source_and_main_authority() -> TestResult {
    let source = "1111111111111111111111111111111111111111";
    let checkout = "2222222222222222222222222222222222222222";
    let tree = "3333333333333333333333333333333333333333";
    let mut view = edited("image-plain", |text| {
        text.replace("attestations = false", "attestations = true").replace("[[image.registry]]", &format!("[image.pinned]\nsource_sha = \"{source}\"\ncheckout_sha = \"{checkout}\"\ntree_sha = \"{tree}\"\npull_request = 192\nimage_run = 123\nci_run = 124\nartifact_id = 125\nartifact_sha256 = \"{}\"\nbinary_sha256 = \"{}\"\n\n[[image.registry]]", "a".repeat(64), "b".repeat(64)))
    })?;
    let lock = RepoPath::new(".velnor/rust-ci.lock")?;
    let original = String::from_utf8(view.files.remove(&lock).ok_or("no lock")?)?;
    view.files.insert(
        lock,
        original.replacen("0.1.116", "0.1.121", 1).into_bytes(),
    );
    let workflow = image(&view)?;
    assert!(
        workflow["jobs"]["image-plain-svc-publish"]["if"]
            .as_str()
            .ok_or("no normal publish condition")?
            .contains("&& false")
    );
    assert!(
        workflow["jobs"]["image-plain-svc-advance"]["needs"]
            .as_array()
            .ok_or("no advance dependencies")?
            .iter()
            .any(|need| need == "image-plain-svc-publish")
    );
    assert!(workflow["jobs"]["image-plain-svc-advance"]["if"].is_null());
    let publish = &workflow["jobs"]["image-plain-svc-pinned-publish"];
    let condition = publish["if"].as_str().ok_or("no condition")?;
    assert_eq!(
        condition,
        "${{ needs.image-gate.outputs.ready == 'true' && (github.event_name == 'push' && github.ref == 'refs/heads/main' && github.repository == 'image-plain') }}"
    );
    assert_eq!(publish["environment"], "images");
    let verify_job = &workflow["jobs"]["image-plain-svc-pinned-verify"];
    assert_private_guard(verify_job, "Upload pinned-plain-svc")?;
    assert_eq!(
        step_named(verify_job, "Upload pinned-plain-svc")?["with"]["retention-days"],
        7
    );
    assert!(
        publish["needs"]
            .as_array()
            .ok_or("no dependencies")?
            .iter()
            .any(|need| need == "image-plain-svc-pinned-verify")
    );
    assert!(verify_job["environment"].is_null());
    let verify = step_named(verify_job, "Verify the pinned reviewed artifact")?;
    let run = verify["run"].as_str().ok_or("no verifier")?;
    for expected in [
        source,
        checkout,
        tree,
        "--pull-request=192",
        "--artifact-id=125",
    ] {
        assert!(run.contains(expected));
    }
    let steps = steps(publish);
    let position = |needle: &str| {
        steps
            .iter()
            .position(|step| {
                step["name"]
                    .as_str()
                    .is_some_and(|name| name.contains(needle))
            })
            .ok_or("missing step")
    };
    assert!(position("Verify the staged binary")? < position("Log in")?);
    assert!(position("Refuse a superseded publication workflow")? < position("Log in")?);
    let push = step_named(publish, "Build and push")?;
    assert_eq!(
        push["with"]["tags"],
        format!("docker.io/acme/plain-svc:sha-{source}")
    );
    let labels = push["with"]["labels"].as_str().ok_or("no labels")?;
    assert!(labels.contains(source) && labels.contains(checkout) && labels.contains(tree));
    assert_eq!(push["with"]["provenance"], "mode=max");
    assert_eq!(push["with"]["sbom"].as_bool(), Some(true));
    let report = step_named(publish, "Record the pinned digest pushed to docker.io")?;
    assert_eq!(report["env"]["SOURCE"], source);
    assert_eq!(report["env"]["CHECKOUT"], checkout);
    assert_eq!(report["env"]["TREE"], tree);
    assert!(rendered("image-plain")?["jobs"]["image-plain-svc-pinned-publish"].is_null());
    let config = RepoPath::new(CONFIG)?;
    let text = String::from_utf8(view.files.remove(&config).ok_or("no config")?)?;
    view.files.insert(
        config,
        text.replace("attestations = true", "attestations = false")
            .into_bytes(),
    );
    assert!(velnor_gen::expected_files(&view).is_err());
    Ok(())
}

#[test]
fn pinned_private_artifact_is_not_reuploaded_from_a_public_repository() -> TestResult {
    let mut view = edited("image-ghcr", |text| {
        text.replacen("[[image.registry]]", &format!("[image.pinned]\nsource_sha = \"{}\"\ncheckout_sha = \"{}\"\ntree_sha = \"{}\"\npull_request = 192\nimage_run = 123\nci_run = 124\nartifact_id = 125\nartifact_sha256 = \"{}\"\nbinary_sha256 = \"{}\"\n\n[[image.registry]]", "1".repeat(40), "2".repeat(40), "3".repeat(40), "a".repeat(64), "b".repeat(64)), 1)
    })?;
    let lock = RepoPath::new(".velnor/rust-ci.lock")?;
    let original = String::from_utf8(view.files.remove(&lock).ok_or("no lock")?)?;
    view.files.insert(
        lock,
        original.replacen("0.1.116", "0.1.121", 1).into_bytes(),
    );
    let workflow = image(&view)?;
    let job = &workflow["jobs"]["image-cluster-svc-pinned-verify"];
    assert_private_guard(job, "Upload pinned-cluster-svc")?;
    Ok(())
}
