// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use velnor_runner_host::{
    ConnectionId, HostConfig, HostError, LaunchMode, RepositoryVisibility, store_secret,
};

use super::{
    ConnectError, ConnectRequest, FakeKeychain, INVENTORY, SERVICE, SOURCE_SHA, connect_with_store,
    request, without_docker_options,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const NOT_ADMITTED: &str = "the repository is public: the host admits a public repository only with --launch-mode rust-runner, a job-authority policy and --source-policy-mode repository";

fn connect_as(
    keychain: &FakeKeychain,
    request: &ConnectRequest<'_>,
    token: &str,
    lookup: Result<RepositoryVisibility, HostError>,
) -> Result<(), ConnectError> {
    connect_with_store(
        &mut token.as_bytes(),
        SERVICE,
        request,
        |service, account, secret| store_secret(keychain, service, account, secret),
        |secret, request| {
            assert_eq!(secret.pat(), Ok(token));
            assert_eq!((request.repository_id, request.repo), (42, "owner/repo"));
            lookup
        },
    )
}

fn official<'a>(state: &'a Path, mode: &'a str) -> ConnectRequest<'a> {
    let events = vec!["push".to_owned()];
    if mode == "repository" {
        ConnectRequest {
            source_policy_mode: "repository",
            branches: Vec::new(),
            events,
            ..request(state, None)
        }
    } else {
        request(state, None)
    }
}

fn rust_runner<'a>(
    state: &'a Path,
    inventory: &'a Path,
    artifact: &'a str,
    mode: &'a str,
) -> ConnectRequest<'a> {
    let branches = if mode == "repository" {
        Vec::new()
    } else {
        vec!["main".to_owned()]
    };
    without_docker_options(ConnectRequest {
        scale_set: "velnor-mac",
        scale_set_labels: vec!["velnor".to_owned(), "velnor-mac".to_owned()],
        platform: "linux/arm64",
        launch_mode: LaunchMode::RustRunner,
        source_policy_mode: if mode == "repository" {
            "repository"
        } else {
            "branch-restricted"
        },
        branches,
        job_authority_inventory: Some(inventory),
        job_authority_generator_source_sha: Some(SOURCE_SHA),
        job_authority_generator_artifact_sha256: Some(artifact),
        job_authority_generation: Some(1),
        ..request(state, None)
    })
}

fn saved(state: &Path) -> Result<HostConfig, Box<dyn std::error::Error>> {
    Ok(HostConfig::parse(&std::fs::read_to_string(
        state.join("host.toml"),
    )?)?)
}

fn visibility(state: &Path) -> Result<RepositoryVisibility, Box<dyn std::error::Error>> {
    let config = saved(state)?;
    Ok(config
        .connection(&ConnectionId::parse("conn-test-1")?)
        .ok_or("connection missing")?
        .repository_visibility)
}

#[test]
fn a_public_repository_is_refused_unless_rust_runner_and_repository_mode() -> TestResult {
    let artifact = "b".repeat(64);
    for (name, launch, mode) in [
        ("official, repository", "official", "repository"),
        (
            "official, branch-restricted",
            "official",
            "branch-restricted",
        ),
        (
            "rust-runner, branch-restricted",
            "rust",
            "branch-restricted",
        ),
    ] {
        for public in [true, false] {
            let temp = tempfile::tempdir()?;
            let state = temp.path().canonicalize()?;
            let inventory = state.join("inventory.json");
            std::fs::write(&inventory, INVENTORY)?;
            let keychain = FakeKeychain::default();
            let request = if launch == "official" {
                official(&state, mode)
            } else {
                rust_runner(&state, &inventory, &artifact, mode)
            };
            let seen = if public {
                RepositoryVisibility::Public
            } else {
                RepositoryVisibility::Private
            };
            let outcome = connect_as(&keychain, &request, "token-0", Ok(seen));
            if public {
                assert_eq!(
                    outcome,
                    Err(ConnectError::Policy(HostError::PublicRepositoryNotAdmitted)),
                    "{name}"
                );
                assert_eq!(
                    ConnectError::Policy(HostError::PublicRepositoryNotAdmitted).to_string(),
                    NOT_ADMITTED
                );
                assert!(!state.join("host.toml").exists(), "{name}");
                assert!(keychain.stored().is_empty(), "{name}");
            } else {
                assert_eq!(outcome, Ok(()), "{name}");
                assert_eq!(visibility(&state)?, RepositoryVisibility::Private, "{name}");
                assert!(!std::fs::read_to_string(state.join("host.toml"))?.contains("visibility"));
            }
        }
    }
    Ok(())
}

#[test]
fn a_public_repository_connects_in_rust_runner_repository_mode() -> TestResult {
    let temp = tempfile::tempdir()?;
    let state = temp.path().canonicalize()?;
    let inventory = state.join("inventory.json");
    std::fs::write(&inventory, INVENTORY)?;
    let artifact = "b".repeat(64);
    let keychain = FakeKeychain::default();
    let request = rust_runner(&state, &inventory, &artifact, "repository");
    assert_eq!(
        connect_as(
            &keychain,
            &request,
            "token-0",
            Ok(RepositoryVisibility::Public)
        ),
        Ok(())
    );
    let text = std::fs::read_to_string(state.join("host.toml"))?;
    assert!(
        text.contains("repository_visibility = \"public\""),
        "{text}"
    );
    assert_eq!(visibility(&state)?, RepositoryVisibility::Public);
    assert_eq!(keychain.stored(), vec![b"token-0".to_vec()]);
    Ok(())
}

#[test]
fn a_failed_lookup_writes_nothing() -> TestResult {
    for failure in [HostError::Endpoint, HostError::Identity] {
        let temp = tempfile::tempdir()?;
        let state = temp.path().canonicalize()?;
        let keychain = FakeKeychain::default();
        let request = official(&state, "branch-restricted");
        assert_eq!(
            connect_as(&keychain, &request, "token-0", Err(failure)),
            Err(ConnectError::Secret(failure))
        );
        assert!(!state.join("host.toml").exists());
        assert_eq!(keychain.stored(), Vec::<Vec<u8>>::new());
    }
    Ok(())
}

#[test]
fn connecting_again_refreshes_the_stored_visibility() -> TestResult {
    let temp = tempfile::tempdir()?;
    let state = temp.path().canonicalize()?;
    let inventory = state.join("inventory.json");
    std::fs::write(&inventory, INVENTORY)?;
    let artifact = "b".repeat(64);
    let keychain = FakeKeychain::default();
    let request = rust_runner(&state, &inventory, &artifact, "repository");
    for seen in [
        RepositoryVisibility::Private,
        RepositoryVisibility::Public,
        RepositoryVisibility::Private,
    ] {
        assert_eq!(connect_as(&keychain, &request, "token-0", Ok(seen)), Ok(()));
        assert_eq!(visibility(&state)?, seen);
        assert_eq!(saved(&state)?.connections().len(), 1);
    }
    let before = std::fs::read(state.join("host.toml"))?;
    let renamed = ConnectRequest {
        scale_set: "velnor-other",
        scale_set_labels: vec!["velnor".to_owned(), "velnor-other".to_owned()],
        ..rust_runner(&state, &inventory, &artifact, "repository")
    };
    assert_eq!(
        connect_as(
            &keychain,
            &renamed,
            "token-0",
            Ok(RepositoryVisibility::Public)
        ),
        Err(ConnectError::Rejected)
    );
    assert_eq!(std::fs::read(state.join("host.toml"))?, before);
    Ok(())
}
