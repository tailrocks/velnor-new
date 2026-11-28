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
