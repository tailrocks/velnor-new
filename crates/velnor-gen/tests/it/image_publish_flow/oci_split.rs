// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_rust::LOCK_PATH;

use crate::facts::TestResult;
use crate::image_workflow::{edited, image, rendered, sample, step_named, steps, uses_of};

const POOL: &str = "ubuntu-26.04-scale-set";
const PUBLISH_POOL: &str = "ubuntu-26.04-scale-set-publish";

fn pinned_at(name: &str, version: &str) -> Result<serde_json::Value, Box<dyn std::error::Error>> {
    let mut view = sample(name)?;
    let lock = String::from_utf8(view.files.remove(&LOCK_PATH).ok_or("no lock")?)?;
    view.files.insert(
        LOCK_PATH,
        lock.replacen("0.1.132", version, 1).into_bytes(),
    );
    image(&view)
}

#[test]
fn helper_floor_splits_publish_at_0_1_132_and_preserves_legacy_at_0_1_131() -> TestResult {
    let legacy = pinned_at("image-plain", "0.1.131")?;
    assert!(legacy["jobs"].get("image-plain-svc-oci").is_none());
    let legacy_publish = &legacy["jobs"]["image-plain-svc-publish"];
    assert_ne!(
        uses_of(legacy_publish, "actions/checkout"),
        [] as [&serde_json::Value; 0]
    );
    assert_ne!(
        uses_of(legacy_publish, "docker/build-push-action"),
        [] as [&serde_json::Value; 0]
    );
    assert_ne!(
        uses_of(legacy_publish, "docker/login-action"),
        [] as [&serde_json::Value; 0]
    );

    for name in ["image-plain", "image-private-handoff"] {
        let prefix = if name == "image-plain" {
            "image-plain-svc"
        } else {
            "image-cluster-svc"
        };
        let split = rendered(name)?;
        let oci = &split["jobs"][format!("{prefix}-oci")];
        assert!(oci.is_object(), "{name}");
        assert_eq!(oci["permissions"], serde_json::json!({"contents": "read"}));
        assert!(oci.get("environment").is_none());
        assert!(oci.get("outputs").is_none());
        let build = step_named(oci, "OCI archive")?;
        assert_eq!(build["with"]["push"], false);
        assert_eq!(
            build["with"]["outputs"],
            "type=oci,dest=${{ runner.temp }}/oci.tar"
        );
        let upload = &uses_of(oci, "actions/upload-artifact")[0]["with"];
        assert_eq!(upload["name"], format!("{prefix}-oci"));
        assert_eq!(upload["path"], "${{ runner.temp }}/oci.tar");
        assert_eq!(upload["retention-days"], 7);

        let publish = &split["jobs"][format!("{prefix}-publish")];
        assert_eq!(publish["environment"], "images");
        assert_eq!(
            uses_of(publish, "actions/checkout"),
            [] as [&serde_json::Value; 0]
        );
        assert_eq!(
            uses_of(publish, "docker/build-push-action"),
            [] as [&serde_json::Value; 0]
        );
        assert_eq!(
            uses_of(publish, "docker/login-action"),
            [] as [&serde_json::Value; 0]
        );
        assert_eq!(
            publish["needs"],
            serde_json::json!([format!("{prefix}-oci"), "image-gate"])
        );
        assert_eq!(publish["outputs"]["digest"], "${{ steps.push.outputs.digest }}");
    }
    Ok(())
}

fn assert_split_oci_job(oci: &serde_json::Value, name: &str) {
    assert_eq!(oci["runs-on"], POOL, "{name}");
    assert_eq!(oci["concurrency"]["cancel-in-progress"], true, "{name}");
    let group = oci["concurrency"]["group"].as_str().unwrap_or_default();
    assert!(group.contains("github.sha"), "{group}");
    let cond = oci["if"].as_str().unwrap_or_default();
    assert!(cond.contains("outputs.live == 'true'"));
    assert!(cond.contains("github.event_name == 'push'"));
    assert!(!cond.contains("pull_request") && !cond.contains("merge_group"));
    let text = oci.to_string();
    for forbidden in ["secrets.", "github.token", "GITHUB_TOKEN", "VELNOR_HUB_"] {
        assert!(!text.contains(forbidden), "{name} -oci leaked {forbidden}");
    }
}

#[test]
fn split_pipeline_isolates_runners_concurrency_conditions_and_step_secrets() -> TestResult {
    for (name, prefix, has_ghcr) in [
        ("image-plain", "image-plain-svc", false),
        ("image-private-handoff", "image-cluster-svc", true),
    ] {
        let workflow = rendered(name)?;
        assert_split_oci_job(&workflow["jobs"][format!("{prefix}-oci")], name);
        let publish = &workflow["jobs"][format!("{prefix}-publish")];
        assert_eq!(publish["runs-on"], PUBLISH_POOL, "{name}");
        assert_eq!(publish["concurrency"]["cancel-in-progress"], false, "{name}");
        let publish_if = publish["if"].as_str().unwrap_or_default();
        assert!(!publish_if.contains("always()"));
        assert!(publish_if.contains("needs.image-gate.outputs.ready == 'true'"));
        assert!(publish.get("env").is_none());
        let expected_perms = if has_ghcr {
            serde_json::json!({"contents": "read", "packages": "write"})
        } else {
            serde_json::json!({"contents": "read"})
        };
        assert_eq!(publish["permissions"], expected_perms, "{name}");
        let download = &uses_of(publish, "actions/download-artifact")[0];
        assert_eq!(download["with"]["name"], format!("{prefix}-oci"));
        assert_eq!(download["with"]["path"], "${{ runner.temp }}/oci");
        assert!(download.get("env").is_none());
        let seal = step_named(publish, "Seal and validate")?;
        assert_eq!(seal["id"], "seal");
        assert_eq!(seal["env"]["COMMIT"], "${{ github.sha }}");
        assert_eq!(seal["env"].as_object().map(serde_json::Map::len), Some(1));
        assert!(
            seal["run"]
                .as_str()
                .is_some_and(|run| run.contains("image seal --archive \"$RUNNER_TEMP/oci/oci.tar\" --revision \"$COMMIT\""))
        );
        let push = step_named(publish, "Push the")?;
        assert_eq!(
            push["env"]["ARCHIVE_SHA256"],
            "${{ steps.seal.outputs.archive-sha256 }}"
        );
        assert_eq!(push["env"]["VELNOR_HUB_USERNAME"], "${{ secrets.DOCKERHUB_USERNAME }}");
        assert_eq!(push["env"]["VELNOR_HUB_TOKEN"], "${{ secrets.DOCKERHUB_TOKEN }}");
        assert_eq!(push["env"].get("GITHUB_TOKEN").is_some(), has_ghcr);
        let ordered = steps(publish);
        let preflight_at = ordered
            .iter()
            .position(|step| step["name"].as_str().is_some_and(|s| s.starts_with("Refuse to push")))
            .ok_or("no preflight")?;
        let push_at = ordered
            .iter()
            .position(|step| step["id"] == "push")
            .ok_or("no push")?;
        assert!(preflight_at < push_at);
    }
    Ok(())
}

#[test]
fn shared_compile_uses_distinct_uncredentialed_oci_artifacts_before_publish() -> TestResult {
    let ws = rendered("image-workspace")?;
    for image in ["multi-bin-svc", "ops-job"] {
        let oci = &ws["jobs"][format!("image-{image}-oci")];
        assert_eq!(oci["needs"], serde_json::json!(["image-multi-bin-svc-build"]));
        assert_eq!(
            uses_of(oci, "actions/upload-artifact")[0]["with"]["name"],
            format!("image-{image}-oci")
        );
        let publish = &ws["jobs"][format!("image-{image}-publish")];
        assert_eq!(
            publish["needs"],
            serde_json::json!([format!("image-{image}-oci"), "image-gate"])
        );
        assert_eq!(
            uses_of(publish, "actions/download-artifact")[0]["with"]["name"],
            format!("image-{image}-oci")
        );
    }
    Ok(())
}

#[test]
fn pinned_flow_at_0_1_132_builds_uncredentialed_oci_before_publish() -> TestResult {
    let source = "1111111111111111111111111111111111111111";
    let checkout = "2222222222222222222222222222222222222222";
    let tree = "3333333333333333333333333333333333333333";
    let view = edited("image-plain", |text| {
        text.replace("attestations = false", "attestations = true").replace(
            "[[image.registry]]",
            &format!(
                "[image.pinned]\nsource_sha = \"{source}\"\ncheckout_sha = \"{checkout}\"\ntree_sha = \"{tree}\"\npull_request = 192\nimage_run = 123\nci_run = 124\nartifact_id = 125\nartifact_sha256 = \"{}\"\nbinary_sha256 = \"{}\"\n\n[[image.registry]]",
                "a".repeat(64),
                "b".repeat(64)
            ),
        )
    })?;
    let workflow = image(&view)?;
    for suffix in ["oci", "publish"] {
        assert!(
            workflow["jobs"][format!("image-plain-svc-{suffix}")]["if"]
                .as_str()
                .is_some_and(|text| text.contains("&& false")),
            "{suffix}"
        );
    }
    let pinned_oci = &workflow["jobs"]["image-plain-svc-pinned-oci"];
    assert_eq!(pinned_oci["needs"], serde_json::json!(["image-plain-svc-pinned-verify"]));
    assert_eq!(pinned_oci["permissions"], serde_json::json!({"contents": "read"}));
    assert!(pinned_oci.get("environment").is_none());
    assert_eq!(pinned_oci["runs-on"], POOL);
    assert_eq!(pinned_oci["concurrency"]["cancel-in-progress"], true);
    assert!(!pinned_oci.to_string().contains("github.token"));
    assert!(!pinned_oci.to_string().contains("secrets."));
    assert_eq!(uses_of(pinned_oci, "actions/checkout")[0]["with"]["ref"], source);
    let build = step_named(pinned_oci, "OCI archive")?;
    assert_eq!(build["with"]["push"], false);
    assert_eq!(build["with"]["provenance"], "mode=max");
    assert_eq!(build["with"]["sbom"], true);
    let labels = build["with"]["labels"].as_str().unwrap_or_default();
    assert!(labels.contains(source) && labels.contains(checkout) && labels.contains(tree));
    assert_eq!(uses_of(pinned_oci, "actions/upload-artifact")[0]["with"]["name"], "pinned-plain-svc-oci");
    let pinned_publish = &workflow["jobs"]["image-plain-svc-pinned-publish"];
    assert_eq!(pinned_publish["needs"], serde_json::json!(["image-plain-svc-pinned-oci", "image-gate"]));
    assert_eq!(pinned_publish["environment"], "images");
    assert_eq!(pinned_publish["runs-on"], PUBLISH_POOL);
    assert_eq!(
        uses_of(pinned_publish, "actions/checkout"),
        [] as [&serde_json::Value; 0]
    );
    assert_eq!(
        uses_of(pinned_publish, "docker/build-push-action"),
        [] as [&serde_json::Value; 0]
    );
    assert_eq!(uses_of(pinned_publish, "actions/download-artifact")[0]["with"]["name"], "pinned-plain-svc-oci");
    let seal = step_named(pinned_publish, "Seal and validate")?;
    assert_eq!(seal["env"]["COMMIT"], source);
    assert!(seal["run"].as_str().is_some_and(|run| run.contains("--attestations")));
    let push = step_named(pinned_publish, "Push the")?;
    assert_eq!(push["env"]["ARCHIVE_SHA256"], "${{ steps.seal.outputs.archive-sha256 }}");
    assert!(push["run"].as_str().is_some_and(|run| run.contains("--tag \"sha-$COMMIT\"") && run.contains("--attestations")));
    assert_eq!(pinned_publish["outputs"]["digest"], "${{ steps.push.outputs.digest }}");
    let report = step_named(pinned_publish, "Record the pinned digest")?;
    assert_eq!(report["env"]["SOURCE"], source);
    assert_eq!(report["env"]["CHECKOUT"], checkout);
    assert_eq!(report["env"]["TREE"], tree);
    Ok(())
}
