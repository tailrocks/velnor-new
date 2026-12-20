// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_gen::{GenerateError, ImageError, expected_files};

use crate::facts::TestResult;
use crate::image_workflow::{SAMPLES, edited, image, jobs, name_of, rendered};

const LEGACY_HOSTED: &str = concat!("ubuntu-", "latest");
const POOL: &str = "ubuntu-26.04-scale-set";
const PUBLISH_POOL: &str = "ubuntu-26.04-scale-set-publish";

#[test]
fn the_polling_gate_and_the_authority_job_never_hold_a_payload_runner() -> TestResult {
    for name in SAMPLES {
        let workflow = rendered(name)?;
        for (id, job) in jobs(&workflow)? {
            if id == "image-gate" || id.ends_with("-authority") {
                assert_ne!(job["runs-on"], POOL, "{name} {id}");
                assert_ne!(job["runs-on"], PUBLISH_POOL, "{name} {id}");
            }
        }
    }
    let plain = rendered("image-plain")?;
    assert_eq!(plain["jobs"]["image-gate"]["runs-on"], "ubuntu-26.04");
    assert_eq!(
        plain["jobs"]["image-plain-svc-authority"]["runs-on"],
        "ubuntu-26.04"
    );
    let ghcr = rendered("image-ghcr")?;
    assert_eq!(ghcr["jobs"]["image-gate"]["runs-on"], "ubuntu-slim");
    assert_eq!(
        ghcr["jobs"]["image-cluster-svc-authority"]["runs-on"],
        LEGACY_HOSTED
    );
    Ok(())
}

#[test]
fn a_configured_control_runner_hosts_the_gate_and_the_authority_job() -> TestResult {
    let view = edited("image-plain", |text| {
        text.replace(
            "attestations = false\n",
            "attestations = false\ncontrol_runner = \"ubuntu-slim\"\n",
        )
    })?;
    let workflow = image(&view)?;
    assert_eq!(workflow["jobs"]["image-gate"]["runs-on"], "ubuntu-slim");
    assert_eq!(
        workflow["jobs"]["image-plain-svc-authority"]["runs-on"],
        "ubuntu-slim"
    );
    Ok(())
}

#[test]
fn registry_jobs_run_on_the_publish_pool_and_pull_request_code_on_the_payload_pool() -> TestResult {
    for name in SAMPLES {
        let workflow = rendered(name)?;
        for (id, job) in jobs(&workflow)? {
            let registry = id.ends_with("-publish") || id.ends_with("-promote");
            let payload = id.ends_with("-build") || id.ends_with("-check") || id.ends_with("-oci");
            if registry {
                assert_eq!(job["runs-on"], PUBLISH_POOL, "{name} {id}");
            }
            if payload {
                assert_eq!(job["runs-on"], POOL, "{name} {id}");
            }
        }
    }
    Ok(())
}

#[test]
fn a_self_hosted_pool_must_name_its_publish_pool_while_a_hosted_runner_needs_none() -> TestResult {
    let shared = edited("image-plain", |text| {
        text.replace("publish_runner = \"ubuntu-26.04-scale-set-publish\"\n", "")
    })?;
    assert!(matches!(
        expected_files(&shared),
        Err(GenerateError::Image(ImageError::PublishPoolShared { .. }))
    ));
    let acknowledged = edited("image-plain", |text| {
        text.replace(
            "publish_runner = \"ubuntu-26.04-scale-set-publish\"",
            "publish_runner = \"ubuntu-26.04-scale-set\"",
        )
    })?;
    let workflow = image(&acknowledged)?;
    assert_eq!(workflow["jobs"]["image-plain-svc-publish"]["runs-on"], POOL);
    let hosted = edited("image-plain", |text| {
        text.replace(
            "runner = \"ubuntu-26.04-scale-set\"\nhosted = false",
            "runner = \"ubuntu-26.04\"\nhosted = true",
        )
        .replace("publish_runner = \"ubuntu-26.04-scale-set-publish\"\n", "")
    })?;
    let workflow = image(&hosted)?;
    for part in ["build", "oci", "publish"] {
        assert_eq!(
            workflow["jobs"][format!("image-{}-{part}", name_of("image-plain"))]["runs-on"],
            "ubuntu-26.04"
        );
    }
    Ok(())
}

#[test]
fn images_cannot_disagree_on_the_one_gate_and_every_runner_must_be_linux_x64() -> TestResult {
    let second = "\n[[image]]\nname = \"other-svc\"\nbins = [\"plain-svc\"]\nstage = \"dist-other\"\ncontrol_runner = \"ubuntu-slim\"\npublish_runner = \"ubuntu-26.04-scale-set-publish\"\n\n[[image.registry]]\nhost = \"ghcr.io\"\nrepository = \"acme/other-svc\"\n";
    let view = edited("image-plain", |text| format!("{text}{second}"))?;
    assert!(matches!(
        expected_files(&view),
        Err(GenerateError::Image(
            ImageError::ControlRunnerDiffers { .. }
        ))
    ));
    for key in ["control_runner", "publish_runner"] {
        let view = edited("image-plain", |text| {
            text.replace(
                "publish_runner = \"ubuntu-26.04-scale-set-publish\"\n",
                &format!("{key} = \"macos-15\"\n"),
            )
        })?;
        assert!(
            matches!(
                expected_files(&view),
                Err(GenerateError::Image(ImageError::NotLinuxRunner { .. }))
            ),
            "{key}: {:?}",
            expected_files(&view).err()
        );
    }
    Ok(())
}

#[test]
fn an_explicit_control_runner_hosts_the_changes_job() -> TestResult {
    let view = edited("image-workspace", |text| {
        text.replace(
            "pr_build = \"inputs\"\n",
            "pr_build = \"inputs\"\ncontrol_runner = \"ubuntu-26.04-scale-set-control\"\n",
        )
    })?;
    let workflow = image(&view)?;
    assert_eq!(
        workflow["jobs"]["image-changes"]["runs-on"],
        "ubuntu-26.04-scale-set-control"
    );
    Ok(())
}

#[test]
fn a_control_or_publish_runner_must_name_linux_x64_even_when_os_is_declared() -> TestResult {
    for (os, key, label, refused) in [
        ("", "control_runner", "build-pool", true),
        ("os = \"linux\"\n", "control_runner", "build-pool", true),
        (
            "os = \"linux\"\n",
            "control_runner",
            "ubuntu-ampere-pool",
            true,
        ),
        ("os = \"linux\"\n", "publish_runner", "build-pool", true),
        (
            "os = \"linux\"\n",
            "control_runner",
            "ubuntu-x64-control-pool",
            false,
        ),
        ("", "control_runner", "linux-pool", true),
        ("os = \"linux\"\n", "control_runner", "linux-pool", true),
        ("", "control_runner", "ubuntu-m1-pool", true),
        ("", "publish_runner", "linux-pool", true),
        ("", "publish_runner", "ubuntu-m1-pool", true),
    ] {
        let view = edited("image-plain", |text| {
            let text = text.replace("hosted = false\n", &format!("hosted = false\n{os}"));
            if key == "publish_runner" {
                text.replace(
                    "publish_runner = \"ubuntu-26.04-scale-set-publish\"",
                    &format!("publish_runner = \"{label}\""),
                )
            } else {
                text.replace(
                    "attestations = false\n",
                    &format!("attestations = false\n{key} = \"{label}\"\n"),
                )
            }
        })?;
        let result = expected_files(&view);
        let not_linux = matches!(
            result,
            Err(GenerateError::Image(ImageError::NotLinuxRunner { .. }))
        );
        assert_eq!(
            not_linux,
            refused,
            "{os}{key} = {label}: {:?}",
            result.err()
        );
        if !refused {
            assert!(result.is_ok(), "{key} = {label}: {:?}", result.err());
        }
    }
    Ok(())
}

#[test]
fn a_control_or_publish_runner_that_names_another_os_or_arch_is_refused() -> TestResult {
    for (key, labels) in [
        (
            "control_runner",
            [
                "mac-arm64-pool",
                "darwin-x64",
                "win64-x64-pool",
                "ubuntu-x64-s390x-pool",
            ]
            .as_slice(),
        ),
        (
            "publish_runner",
            [
                "mac-arm64-pool",
                "darwin-x64",
                "win64-x64-pool",
                "ubuntu-x64-s390x-pool",
                "arm",
                "velnor-arm-publish",
                "velnor-mac-box",
                "ubuntu-x64-s390x",
            ]
            .as_slice(),
        ),
    ] {
        for label in labels {
            let view = edited("image-plain", |text| {
                text.replace(
                    "publish_runner = \"ubuntu-26.04-scale-set-publish\"\n",
                    &format!("{key} = \"{label}\"\n"),
                )
            })?;
            assert!(
                matches!(
                    expected_files(&view),
                    Err(GenerateError::Image(ImageError::NotLinuxRunner { .. }))
                ),
                "{key} {label}: {:?}",
                expected_files(&view).err()
            );
        }
    }
    Ok(())
}

#[test]
fn a_hosted_root_that_is_not_linux_x64_cannot_hold_the_registry_credentials() -> TestResult {
    let view = edited("image-plain", |text| {
        text.replace(
            "runner = \"ubuntu-26.04-scale-set\"\nhosted = false\nfork_runner = \"ubuntu-26.04\"",
            "runner = \"velnor-mac-box\"\nhosted = true",
        )
        .replace("publish_runner = \"ubuntu-26.04-scale-set-publish\"\n", "")
    })?;
    assert!(
        matches!(
            expected_files(&view),
            Err(GenerateError::Image(ImageError::NotLinuxRunner { .. }))
        ),
        "{:?}",
        expected_files(&view).err()
    );
    Ok(())
}

#[test]
fn an_image_runner_that_names_another_arch_is_refused_even_with_a_separate_publish_pool()
-> TestResult {
    for label in [
        "linux-arm64-graviton",
        "ubuntu-x64-s390x-pool",
        "ubuntu-x64-altra",
    ] {
        let view = edited("image-plain", |text| {
            text.replace(
                "runner = \"ubuntu-26.04-scale-set\"\nhosted = false\nfork_runner = \"ubuntu-26.04\"",
                &format!("runner = \"{label}\"\nhosted = false"),
            )
        })?;
        assert!(
            matches!(
                expected_files(&view),
                Err(GenerateError::Image(ImageError::NotLinuxRunner { .. }))
            ),
            "{label}: {:?}",
            expected_files(&view).err()
        );
    }
    Ok(())
}
