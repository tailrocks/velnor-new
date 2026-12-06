// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use velnor_runner_host::HostError;

use super::super::connect::{ConnectError, connect_with_store};
use super::{FakeKeychain, INVENTORY, SERVICE, SOURCE_SHA, connect, policy_file, request};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn rotation(connected: u64, requested: u64) -> Result<(), ConnectError> {
    Err(ConnectError::Policy(HostError::JobAuthorityRotation {
        connected,
        requested,
    }))
}

fn connected_at(state: &Path, keychain: &FakeKeychain, generation: u64) -> TestResult {
    let name = format!("generation-{generation}.json");
    let policy = policy_file(state, &name, generation)?;
    assert_eq!(
        connect(keychain, &request(state, Some(&policy)), "token"),
        Ok(())
    );
    Ok(())
}

fn first_generation(state: &Path, keychain: &FakeKeychain) -> TestResult {
    assert_eq!(connect(keychain, &request(state, None), "token"), Ok(()));
    connected_at(state, keychain, 1)
}

fn host_toml(state: &Path) -> std::io::Result<String> {
    std::fs::read_to_string(state.join("host.toml"))
}

#[test]
fn connect_rotates_to_generation_plus_one_and_stores_the_credential() -> TestResult {
    let temp = tempfile::tempdir()?;
    let state = temp.path().canonicalize()?;
    let keychain = FakeKeychain::default();
    first_generation(&state, &keychain)?;
    assert!(host_toml(&state)?.contains("generation = 1"));
    let second = policy_file(&state, "second.json", 2)?;

    assert_eq!(
        connect(&keychain, &request(&state, Some(&second)), "token-2"),
        Ok(())
    );
    let rotated = host_toml(&state)?;
    assert!(rotated.contains("generation = 2") && !rotated.contains("generation = 1"));
    assert_eq!(keychain.stored(), vec![b"token-2".to_vec()]);

    assert_eq!(
        connect(&keychain, &request(&state, Some(&second)), "token-3"),
        Ok(())
    );
    assert_eq!(host_toml(&state)?, rotated);
    Ok(())
}

#[test]
fn connect_refuses_generation_plus_two_and_names_the_cause() -> TestResult {
    let temp = tempfile::tempdir()?;
    let state = temp.path().canonicalize()?;
    let keychain = FakeKeychain::default();
    first_generation(&state, &keychain)?;
    let before = host_toml(&state)?;
    let skipped = policy_file(&state, "skipped.json", 3)?;

    assert_eq!(
        connect(&keychain, &request(&state, Some(&skipped)), "token-2"),
        rotation(1, 3)
    );
    assert_eq!(host_toml(&state)?, before);
    assert_eq!(keychain.stored(), vec![b"token".to_vec()]);
    Ok(())
}

#[test]
fn connect_refuses_a_generation_that_is_not_higher_and_names_the_cause() -> TestResult {
    let temp = tempfile::tempdir()?;
    let state = temp.path().canonicalize()?;
    let keychain = FakeKeychain::default();
    first_generation(&state, &keychain)?;
    connected_at(&state, &keychain, 2)?;
    let before = host_toml(&state)?;
    let lower = policy_file(&state, "lower.json", 1)?;

    assert_eq!(
        connect(&keychain, &request(&state, Some(&lower)), "token-2"),
        rotation(2, 1)
    );
    assert_eq!(host_toml(&state)?, before);
    Ok(())
}

#[test]
fn interrupted_write_never_modifies_the_old_host_toml_in_place() -> TestResult {
    let temp = tempfile::tempdir()?;
    let state = temp.path().canonicalize()?;
    let keychain = FakeKeychain::default();
    first_generation(&state, &keychain)?;
    let before = host_toml(&state)?;
    let pinned = state.join("pinned-host.toml");
    std::fs::hard_link(state.join("host.toml"), &pinned)?;
    let second = policy_file(&state, "second.json", 2)?;

    assert_eq!(
        connect(&keychain, &request(&state, Some(&second)), "token-2"),
        Ok(())
    );

    assert!(host_toml(&state)?.contains("generation = 2"));
    assert_eq!(std::fs::read_to_string(&pinned)?, before);
    let leftovers = std::fs::read_dir(&state)?
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().contains(".tmp-"))
        .count();
    assert_eq!(leftovers, 0);
    Ok(())
}

#[test]
fn interrupted_write_after_a_failed_credential_store_keeps_the_old_policy_and_a_retry_converges()
-> TestResult {
    let temp = tempfile::tempdir()?;
    let state = temp.path().canonicalize()?;
    let keychain = FakeKeychain::default();
    first_generation(&state, &keychain)?;
    let before = host_toml(&state)?;
    let second = policy_file(&state, "second.json", 2)?;

    let interrupted = connect_with_store(
        &mut b"token-2".as_slice(),
        SERVICE,
        &request(&state, Some(&second)),
        |_, _, _| Err(HostError::Config),
        |_, _| Ok(velnor_runner_host::RepositoryVisibility::Private),
    );

    assert!(interrupted.is_err());
    assert_eq!(host_toml(&state)?, before);
    assert_eq!(
        connect(&keychain, &request(&state, Some(&second)), "token-2"),
        Ok(())
    );
    assert!(host_toml(&state)?.contains("generation = 2"));
    Ok(())
}

#[test]
fn connect_with_an_inventory_refuses_generation_plus_three_and_names_the_cause() -> TestResult {
    let temp = tempfile::tempdir()?;
    let state = temp.path().canonicalize()?;
    let keychain = FakeKeychain::default();
    assert_eq!(connect(&keychain, &request(&state, None), "token"), Ok(()));
    let inventory = state.join("inventory.json");
    std::fs::write(&inventory, INVENTORY)?;
    let artifact = "b".repeat(64);
    let with_generation = |generation| super::super::connect::ConnectRequest {
        job_authority_inventory: Some(&inventory),
        job_authority_generator_source_sha: Some(SOURCE_SHA),
        job_authority_generator_artifact_sha256: Some(&artifact),
        job_authority_generation: Some(generation),
        ..request(&state, None)
    };
    assert_eq!(connect(&keychain, &with_generation(1), "token"), Ok(()));
    let before = host_toml(&state)?;

    assert_eq!(
        connect(&keychain, &with_generation(4), "token-2"),
        rotation(1, 4)
    );
    assert_eq!(host_toml(&state)?, before);
    assert_eq!(connect(&keychain, &with_generation(2), "token-2"), Ok(()));
    assert!(host_toml(&state)?.contains("generation = 2"));
    Ok(())
}
