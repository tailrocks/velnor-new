// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_runner_host::LaunchMode;

use super::{
    ConnectError, ConnectRequest, FakeKeychain, INVENTORY, SOURCE_SHA, connect, request,
    without_docker_options,
};

#[test]
fn connect_rust_runner_without_docker_or_budgets() -> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let state = temp.path().canonicalize()?;
    let keychain = FakeKeychain::default();
    let inventory = state.join("inventory.json");
    std::fs::write(&inventory, INVENTORY)?;
    let artifact = "b".repeat(64);
    let rust = without_docker_options(ConnectRequest {
        scale_set: "velnor-mac",
        scale_set_labels: vec!["velnor".to_owned(), "velnor-mac".to_owned()],
        platform: "linux/arm64",
        launch_mode: LaunchMode::RustRunner,
        job_authority_inventory: Some(&inventory),
        job_authority_generator_source_sha: Some(SOURCE_SHA),
        job_authority_generator_artifact_sha256: Some(&artifact),
        job_authority_generation: Some(1),
        ..request(&state, None)
    });
    assert_eq!(connect(&keychain, &rust, "token-0"), Ok(()));
    let text = std::fs::read_to_string(state.join("host.toml"))?;
    for absent in ["dind_", "endpoint", "[host.resources]"] {
        assert!(!text.contains(absent), "{text}");
    }

    let official_dir = tempfile::tempdir()?;
    let official_state = official_dir.path().canonicalize()?;
    let official = ConnectRequest {
        endpoint: None,
        ..request(&official_state, None)
    };
    assert_eq!(
        connect(&FakeKeychain::default(), &official, "token-0"),
        Err(ConnectError::Config)
    );
    Ok(())
}

#[test]
fn connect_official_runner_rejects_partial_budgets() -> Result<(), Box<dyn std::error::Error>> {
    type Strip = for<'a> fn(ConnectRequest<'a>) -> ConnectRequest<'a>;
    let cases: [(&str, Strip); 7] = [
        ("runner cpu only", |r| ConnectRequest {
            runner_memory_bytes: None,
            dind_cpu_millicores: None,
            dind_memory_bytes: None,
            operational_memory_reserve_bytes: None,
            ..r
        }),
        ("no runner cpu", |r| ConnectRequest {
            runner_cpu_millicores: None,
            ..r
        }),
        ("no runner memory", |r| ConnectRequest {
            runner_memory_bytes: None,
            ..r
        }),
        ("no dind cpu", |r| ConnectRequest {
            dind_cpu_millicores: None,
            ..r
        }),
        ("no dind memory", |r| ConnectRequest {
            dind_memory_bytes: None,
            ..r
        }),
        ("no reserve", |r| ConnectRequest {
            operational_memory_reserve_bytes: None,
            ..r
        }),
        ("endpoint only", |r| ConnectRequest {
            docker_context: None,
            ..without_docker_options(ConnectRequest {
                endpoint: Some("unix:///var/run/docker.sock"),
                ..r
            })
        }),
    ];
    for (name, strip) in cases {
        let temp = tempfile::tempdir()?;
        let state = temp.path().canonicalize()?;
        let keychain = FakeKeychain::default();
        let broken = strip(request(&state, None));
        assert_eq!(
            connect(&keychain, &broken, "token-0"),
            Err(ConnectError::Config),
            "{name}"
        );
        assert!(keychain.stored().is_empty(), "{name}");
        assert!(!state.join("host.toml").exists(), "{name}");
    }
    Ok(())
}
