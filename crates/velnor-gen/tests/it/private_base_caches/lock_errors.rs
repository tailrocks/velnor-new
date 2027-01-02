// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_gen::expected_with_notes;
use velnor_model::RepoView;

use super::{GIT_LOCK, REFUSED_NOTE, SAVING_NOTE, consumer, lane, text_and_notes};
use crate::facts::{TestResult, path};
use crate::private_sources::private_repo;

const REVISION_LOCK: &str = r#"version = 4

[[package]]
name = "package-0"
version = "0.1.0"
dependencies = [
 "core-lib 0.3.0 (git+https://github.com/acme/other-lib?branch=main)",
 "org-proto 0.1.0 (git+https://github.com/acme/shared-lib?rev=1111111111111111111111111111111111111111)",
 "org-proto 0.2.0 (git+https://github.com/acme/shared-lib?rev=2222222222222222222222222222222222222222)",
]

[[package]]
name = "org-proto"
version = "0.1.0"
source = "git+https://github.com/acme/shared-lib?rev=1111111111111111111111111111111111111111#aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"

[[package]]
name = "org-proto"
version = "0.2.0"
source = "git+https://github.com/acme/shared-lib?rev=2222222222222222222222222222222222222222#bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
dependencies = [
 "core-lib 0.3.0 (git+https://github.com/acme/other-lib?branch=main)",
]

[[package]]
name = "core-lib"
version = "0.3.0"
source = "git+https://github.com/acme/other-lib?branch=main#cccccccccccccccccccccccccccccccccccccccc"
"#;

fn generation_error(
    repo: &RepoView,
) -> Result<velnor_gen::GenerateError, Box<dyn std::error::Error>> {
    let mut locked = repo.clone();
    crate::facts::lock_pinned_tools(&mut locked)?;
    match expected_with_notes(&locked) {
        Ok(_) => Err("generation unexpectedly succeeded".into()),
        Err(error) => Ok(error),
    }
}

fn assert_detect_error(
    repo: &RepoView,
    expected_path: &str,
    expected_reason: fn(&velnor_rust::Reason) -> bool,
) -> TestResult {
    let error = generation_error(repo)?;
    match &error {
        velnor_gen::GenerateError::Detect(velnor_rust::DetectError::Invalid { path, reason }) => {
            assert_eq!(path.as_str(), expected_path, "{reason:?}");
            assert!(expected_reason(reason), "{reason:?}");
        }
        other => return Err(format!("expected a detect error, got {other:?}").into()),
    }
    Ok(())
}

#[test]
fn duplicate_git_revisions_save_the_private_base_target_caches() -> TestResult {
    let repo = consumer("0.1.135", REVISION_LOCK, "")?;
    let (text, notes) = text_and_notes(&repo)?;
    let lane = lane(&text)?;
    for present in [
        "Restore the target cache",
        "Save the target cache",
        "Save the sources cache",
        "Fetch the sources of every root",
    ] {
        assert!(lane.contains(present), "{present} missing:\n{lane}");
    }
    assert!(
        notes.iter().any(|note| note.contains(SAVING_NOTE)),
        "{notes:?}"
    );
    assert!(
        notes.iter().all(|note| !note.contains(REFUSED_NOTE)),
        "{notes:?}"
    );
    Ok(())
}

#[test]
fn a_malformed_or_unresolvable_lock_is_reported_instead_of_suppressing_the_target_cache()
-> TestResult {
    let malformed = "version = 4\n\n[[package\nname = \"shared\"\n";
    let unresolvable = "version = 4\n\n[[package]]\nname = \"package-0\"\nversion = \"0.1.0\"\ndependencies = [\n \"missing 1.0.0 (registry+https://example.invalid/index)\",\n]\n\n[[package]]\nname = \"shared\"\nversion = \"1.0.0\"\nsource = \"git+https://github.com/acme/shared-lib?branch=main#0123456789abcdef\"\n";
    for lock in [malformed, unresolvable] {
        let repo = consumer("0.1.135", lock, "")?;
        assert_detect_error(&repo, "Cargo.lock", |reason| {
            matches!(reason, velnor_rust::Reason::CargoLock(_))
        })?;
    }
    Ok(())
}

#[test]
fn a_non_utf8_lock_is_reported_instead_of_suppressing_the_target_cache() -> TestResult {
    let mut lock = consumer("0.1.135", GIT_LOCK, "")?;
    lock.files
        .insert(path("Cargo.lock")?, vec![0xff, 0xfe, 0x00]);
    assert_detect_error(&lock, "Cargo.lock", |reason| {
        matches!(reason, velnor_rust::Reason::NotUtf8)
    })
}

#[test]
fn a_non_utf8_config_is_reported_instead_of_suppressing_the_target_cache() -> TestResult {
    let mut config = consumer("0.1.135", GIT_LOCK, "")?;
    config
        .files
        .insert(path(".cargo/config.toml")?, vec![0xff, 0xfe, 0x00]);
    assert_detect_error(&config, ".cargo/config.toml", |reason| {
        matches!(reason, velnor_rust::Reason::NotUtf8)
    })
}

#[test]
fn a_malformed_cargo_config_is_reported_with_its_own_path() -> TestResult {
    let mut repo = consumer("0.1.135", GIT_LOCK, "")?;
    repo.files
        .insert(path(".cargo/config.toml")?, b"[net]\noffline = \n".to_vec());
    let error = generation_error(&repo)?;
    match &error {
        velnor_gen::GenerateError::Detect(velnor_rust::DetectError::Invalid { path, reason }) => {
            assert_eq!(path.as_str(), ".cargo/config.toml", "{reason:?}");
            assert!(
                matches!(reason, velnor_rust::Reason::Syntax(_)),
                "{reason:?}"
            );
        }
        other => return Err(format!("expected a config detect error, got {other:?}").into()),
    }
    Ok(())
}

#[test]
fn a_config_that_reaches_no_root_does_not_affect_the_private_base_target_cache() -> TestResult {
    let mut repo = consumer("0.1.135", GIT_LOCK, "")?;
    repo.files.insert(
        path("other/.cargo/config.toml")?,
        b"[source.crates-io]\nreplace-with = \"private\"\n".to_vec(),
    );
    let (text, notes) = text_and_notes(&repo)?;
    assert!(text.contains("Save the target cache"), "{text}");
    assert!(
        notes.iter().any(|note| note.contains(SAVING_NOTE)),
        "{notes:?}"
    );
    Ok(())
}

#[test]
fn without_private_sources_a_malformed_lock_is_left_to_the_existing_checks() -> TestResult {
    let mut repo = private_repo(&["Cargo.toml"], "full_run = 'off'\n", "0.1.135")?;
    repo.files.insert(
        path("Cargo.lock")?,
        b"version = 4\n\n[[package]]\nname = \"broken\"\n".to_vec(),
    );
    crate::facts::lock_pinned_tools(&mut repo)?;
    if let Err(error) = expected_with_notes(&repo) {
        let from_only_private_git = match &error {
            velnor_gen::GenerateError::Detect(velnor_rust::DetectError::Invalid {
                path,
                reason,
            }) => {
                path.as_str() == "Cargo.lock"
                    && matches!(
                        reason,
                        velnor_rust::Reason::CargoLock(_) | velnor_rust::Reason::NotUtf8
                    )
            }
            _ => false,
        };
        assert!(!from_only_private_git, "{error:?}");
    }
    Ok(())
}
