// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_gen::expected_with_notes;
use velnor_model::RepoView;

use crate::archive::jobs_of;
use crate::base_save::{names, step};
use crate::facts::{TestResult, path};
use crate::pipeline::workflow;
use crate::private_sources::{SECTION, private_repo, section_at};
use crate::private_sources_handoff::HANDOFF_SECTION;

pub(crate) const GIT_LOCK: &str = "version = 4\n\n[[package]]\nname = \"package-0\"\nversion = \"0.1.0\"\n\n[[package]]\nname = \"shared\"\nversion = \"1.0.0\"\nsource = \"git+https://github.com/acme/shared-lib?branch=main#0123456789abcdef\"\n";
const VERDICT: &str = "steps.private_repo.outputs.private == ''true''";
const SAVING_NOTE: &str = "only while GitHub reports this repository private";
const REFUSED_NOTE: &str =
    "base caches are not saved because this repository has private dependencies";

fn consumer(
    helper: &str,
    lock: &str,
    config: &str,
) -> Result<RepoView, Box<dyn std::error::Error>> {
    let mut repo = private_repo(&["Cargo.toml"], &format!("{}{config}", section_at(helper)), helper)?;
    repo.files
        .insert(path("Cargo.lock")?, lock.as_bytes().to_vec());
    Ok(repo)
}

fn lane(text: &str) -> Result<String, Box<dyn std::error::Error>> {
    jobs_of(text)
        .into_iter()
        .find(|(_, block)| block.contains("Restore the target cache"))
        .map(|(_, block)| block)
        .ok_or_else(|| "no lane restores the target cache".into())
}

fn text_and_notes(repo: &RepoView) -> Result<(String, Vec<String>), Box<dyn std::error::Error>> {
    let mut locked = repo.clone();
    crate::facts::lock_pinned_tools(&mut locked)?;
    let (mut files, notes) = expected_with_notes(&locked)?;
    let text = files
        .remove(&path(".github/workflows/ci.yml")?)
        .ok_or("no workflow")?;
    Ok((text, notes))
}

#[test]
fn a_private_consumer_with_an_older_helper_restores_and_saves_both_base_caches() -> TestResult {
    let repo = consumer("0.1.135", GIT_LOCK, "")?;
    let (text, notes) = text_and_notes(&repo)?;
    let lane = lane(&text)?;
    for present in [
        "Restore the sources cache",
        "Restore the target cache",
        "Save the target cache",
        "Save the sources cache",
        "Decide whether to save the build directory",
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
fn a_helper_below_the_recheck_floor_notes_that_private_base_saves_are_refused() -> TestResult {
    let (text, notes) = text_and_notes(&consumer("0.1.134", GIT_LOCK, "")?)?;
    let lane = lane(&text)?;
    assert!(lane.contains("Restore the sources cache"), "{lane}");
    assert!(lane.contains("Restore the target cache"), "{lane}");
    assert!(!lane.contains("Save the sources cache"), "{lane}");
    assert!(!lane.contains("Save the target cache"), "{lane}");
    assert!(notes.iter().any(|note| note.contains(REFUSED_NOTE)), "{notes:?}");
    assert!(notes.iter().all(|note| !note.contains(SAVING_NOTE)), "{notes:?}");
    Ok(())
}

#[test]
fn a_lane_that_saves_no_sources_still_tells_the_decision_that_the_sources_restore_hit() -> TestResult
{
    let mut repo = private_repo(
        &["Cargo.toml"],
        &format!("shape = \"lint-test\"\n{HANDOFF_SECTION}"),
        "0.1.135",
    )?;
    repo.files
        .insert(path("Cargo.lock")?, GIT_LOCK.as_bytes().to_vec());
    let text = workflow(&repo)?;
    let target_only: Vec<String> = jobs_of(&text)
        .into_iter()
        .map(|(_, block)| block)
        .filter(|block| {
            block.contains("Decide whether to save the build directory")
                && !block.contains("Save the sources cache")
        })
        .collect();
    assert!(!target_only.is_empty(), "no lane saves no sources");
    for block in target_only {
        assert!(
            step(&block, "Restore the sources cache").is_some(),
            "{block}"
        );
        let decide =
            step(&block, "Decide whether to save the build directory").ok_or("no decide")?;
        assert!(
            decide.contains("VELNOR_SOURCES_RESTORED: '${{ steps.sources_")
                && decide.contains(".outputs.cache-hit }}'"),
            "{decide}"
        );
    }
    Ok(())
}

#[test]
fn the_sources_cache_saves_the_cargo_downloads_and_nothing_that_holds_a_credential() -> TestResult {
    let text = workflow(&consumer("0.1.135", GIT_LOCK, "")?)?;
    let lane = lane(&text)?;
    for name in ["Restore the sources cache", "Save the sources cache"] {
        let block = step(&lane, name).ok_or(name)?;
        let paths: Vec<&str> = block
            .lines()
            .skip_while(|line| !line.trim_start().starts_with("path: |"))
            .skip(1)
            .take_while(|line| line.starts_with("            "))
            .map(str::trim)
            .collect();
        assert_eq!(
            paths,
            [
                "~/.cargo/registry/index",
                "~/.cargo/registry/cache",
                "~/.cargo/git/db"
            ],
            "{name}"
        );
    }
    Ok(())
}

#[test]
fn a_lock_that_is_not_only_git_or_a_cargo_config_with_registries_keeps_the_refusal() -> TestResult {
    let registry = GIT_LOCK.replace(
        "git+https://github.com/acme/shared-lib?branch=main#0123456789abcdef",
        "registry+https://registry.example.invalid/index",
    );
    let patched = format!("{GIT_LOCK}\n[[patch.unused]]\nname = \"secret\"\nversion = \"1.0.0\"\n");
    for lock in [registry, patched] {
        let (text, notes) = text_and_notes(&consumer("0.1.135", &lock, "")?)?;
        assert!(!text.contains("Save the target cache"), "{lock}");
        assert!(
            notes.iter().any(|note| note.contains(REFUSED_NOTE)),
            "{notes:?}"
        );
    }
    let mut repo = consumer("0.1.135", GIT_LOCK, "")?;
    repo.files.insert(
        path(".cargo/config.toml")?,
        b"[registries.private]\nindex = \"sparse+https://registry.example.invalid/\"\n".to_vec(),
    );
    let (text, notes) = text_and_notes(&repo)?;
    assert!(!text.contains("Save the target cache"));
    assert!(
        notes.iter().any(|note| note.contains(REFUSED_NOTE)),
        "{notes:?}"
    );
    Ok(())
}

#[test]
fn without_the_private_sources_table_private_git_dependencies_still_save_nothing() -> TestResult {
    let mut repo = consumer("0.1.135", GIT_LOCK, "")?;
    repo.files.insert(
        path(".velnor/rust-ci.toml")?,
        b"full_run = 'off'\n".to_vec(),
    );
    let (text, notes) = text_and_notes(&repo)?;
    assert!(!text.contains("Save the target cache"));
    assert!(!text.contains("cache private-repo"));
    assert!(
        notes.iter().any(|note| note.contains(REFUSED_NOTE)),
        "{notes:?}"
    );
    Ok(())
}

#[test]
fn a_repository_without_private_dependencies_has_no_verdict_step() -> TestResult {
    let repo = private_repo(&["Cargo.toml"], SECTION, "0.1.112")?;
    let text = workflow(&repo)?;
    assert!(text.contains("Save the target cache"));
    assert!(!text.contains("cache private-repo"));
    assert!(!text.contains("private_repo"));
    Ok(())
}

#[test]
fn the_merge_queue_check_runs_before_either_base_cache_restore() -> TestResult {
    let lane = lane(&workflow(&consumer("0.1.135", GIT_LOCK, "")?)?)?;
    let names = names(&lane);
    let at = |name: &str| names.iter().position(|each| each == name);
    let check = at("Check that the merge queue entry is not from a fork");
    assert!(check.is_some(), "{names:?}");
    assert_eq!(
        names
            .iter()
            .filter(|each| *each == "Check that the merge queue entry is not from a fork")
            .count(),
        1,
        "{names:?}"
    );
    for restore in ["Restore the sources cache", "Restore the target cache"] {
        assert!(check < at(restore), "{restore}: {names:?}");
    }
    let check = step(&lane, "Check that the merge queue entry is not from a fork")
        .ok_or("no merge queue check")?;
    assert!(!check.contains("cache-hit"), "{check}");
    Ok(())
}

#[test]
fn a_cargo_config_the_runtime_would_refuse_keeps_the_generated_refusal() -> TestResult {
    for config in [
        "[registry]\ndefault = \"private\"\n",
        "paths = [\"../shared\"]\n",
        "[patch.crates-io]\nfoo = { path = \"../foo\" }\n",
    ] {
        let mut repo = consumer("0.1.135", GIT_LOCK, "")?;
        repo.files
            .insert(path(".cargo/config.toml")?, config.as_bytes().to_vec());
        let (text, notes) = text_and_notes(&repo)?;
        assert!(!text.contains("Save the target cache"), "{config}");
        assert!(!text.contains("cache private-repo"), "{config}");
        assert!(
            notes.iter().any(|note| note.contains(REFUSED_NOTE)),
            "{config}: {notes:?}"
        );
    }
    Ok(())
}

#[test]
fn a_declared_public_dependency_beside_a_private_one_saves_only_behind_the_verdict() -> TestResult {
    let sha = "0123456789abcdef0123456789abcdef01234567";
    let lock = format!(
        "{GIT_LOCK}\n[[package]]\nname = \"open\"\nversion = \"1.0.0\"\nsource = \"git+https://github.com/acme/open-lib#{sha}\"\n"
    );
    let declared = "[public_sources]\ngit = ['https://github.com/acme/open-lib']\n";
    let (text, notes) = text_and_notes(&consumer("0.1.135", &lock, declared)?)?;
    let lane = lane(&text)?;
    assert!(lane.contains("Save the target cache"), "{lane}");
    assert!(lane.contains(VERDICT), "{lane}");
    assert!(
        notes.iter().any(|note| note.contains(SAVING_NOTE)),
        "{notes:?}"
    );
    Ok(())
}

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
