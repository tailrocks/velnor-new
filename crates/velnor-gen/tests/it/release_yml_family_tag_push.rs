// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;

use velnor_gen::{GenerateError, expected_files};
use velnor_model::{HelperVersion, RepoPath, RepoView};
use velnor_release::{FamilyError, ReleaseError};
use velnor_rust::{CONFIG_PATH, LOCK_PATH};

use crate::private_sources::section_at;
use crate::release_family_fixture::{HELPER, generate, refused_releasing, tools_like};
use crate::release_fixture::{APP, RELEASE_HELPER_FLOOR, LOCK, jobs, release_plz, release_view, steps};
use crate::release_yml_binaries::{job, permissions, runs};
use crate::yaml_tree::Node;

mod io_release_tag_push_cargo_config;
mod release_tag_push_cargo_config;

type TestResult = Result<(), Box<dyn Error>>;

const TAG_PUSH: &str = "family_trigger = \"tag_push\"\ncommit_file = true\n";

#[test]
fn a_tag_push_family_starts_on_the_family_tag_glob_and_has_no_release_plz_jobs() -> TestResult {
    let (_, below_floor) = generate("0.1.125", &tools_like(TAG_PUSH))?;
    assert_eq!(
        below_floor
            .at(&["concurrency", "group"])
            .and_then(Node::text),
        Some("release-${{ github.sha }}")
    );
    let (text, tree) = generate("0.1.128", &tools_like(TAG_PUSH))?;
    assert_eq!(
        tree.at(&["concurrency", "group"]).and_then(Node::text),
        Some("release-${{ github.ref }}")
    );
    assert_eq!(
        tree.at(&["on", "push", "tags"]).map(Node::texts),
        Some(vec!["tools-v*"])
    );
    assert_eq!(tree.get("on").map(Node::keys), Some(vec!["push"]));
    assert!(!text.contains("workflow_run"));
    let ids: BTreeSet<&str> = jobs(&tree)?.into_iter().map(|(id, _)| id).collect();
    assert_eq!(
        ids,
        BTreeSet::from([
            "gate",
            "family-versions",
            "family",
            "build-app-linux-x64",
            "build-app-linux-arm64",
            "build-tools-linux-x64",
            "build-tools-linux-arm64",
            "sums-family",
            "publish-family",
        ])
    );
    Ok(())
}

#[test]
fn every_tag_push_job_condition_is_bound_to_the_pushed_tag() -> TestResult {
    let (_, tree) = generate(HELPER, &tools_like(TAG_PUSH))?;
    let gate = job(&tree, "gate")?;
    assert_eq!(
        gate.get("if").and_then(Node::text),
        Some("${{ github.ref_type == 'tag' }}")
    );
    for (id, member) in jobs(&tree)? {
        let condition = member.get("if").and_then(Node::text).ok_or("no if")?;
        assert!(
            condition.contains("github.ref_type == 'tag'"),
            "{id}: {condition}"
        );
        assert!(!condition.contains("workflow_run"), "{id}: {condition}");
        assert!(
            !condition.contains("head_sha == github.sha"),
            "{id}: {condition}"
        );
    }
    Ok(())
}

#[test]
fn the_gate_reads_the_pushed_commit_and_requires_it_on_the_default_branch() -> TestResult {
    let (_, tree) = generate(HELPER, &tools_like(TAG_PUSH))?;
    let gate = job(&tree, "gate")?;
    let commands = runs(gate);
    assert!(
        commands
            .iter()
            .any(|run| run.contains("compare/$DEFAULT_BRANCH...$COMMIT"))
    );
    let check = steps(gate)
        .iter()
        .find(|step| {
            step.get("run")
                .and_then(Node::text)
                .is_some_and(|run| run.starts_with("velnor-ci release-gate"))
        })
        .ok_or("no release-gate")?;
    assert_eq!(
        check.at(&["env", "COMMIT"]).and_then(Node::text),
        Some("${{ github.sha }}")
    );
    assert_eq!(
        permissions(gate)
            .iter()
            .filter(|(_, access)| access != "read")
            .count(),
        0
    );
    Ok(())
}

#[test]
fn the_family_job_refuses_a_pushed_tag_that_is_not_the_family_tag_of_the_versions() -> TestResult {
    let (_, tree) = generate(HELPER, &tools_like(TAG_PUSH))?;
    let command = runs(job(&tree, "family")?)
        .into_iter()
        .find(|run| run.starts_with("velnor-ci release family-tag"))
        .ok_or("no family-tag")?;
    assert!(command.contains("--pushed-tag=\"$PUSHED_TAG\""));
    assert!(command.contains("--verified-commit=\"$COMMIT\""));
    let family = job(&tree, "family")?;
    let step = steps(family)
        .iter()
        .find(|step| step.get("run").and_then(Node::text) == Some(command))
        .ok_or("no step")?;
    assert_eq!(
        step.at(&["env", "PUSHED_TAG"]).and_then(Node::text),
        Some("${{ github.ref_name }}")
    );
    assert_eq!(
        step.at(&["env", "COMMIT"]).and_then(Node::text),
        Some("${{ github.sha }}")
    );
    Ok(())
}

#[test]
fn tag_push_needs_a_helper_that_checks_the_pushed_tag() -> TestResult {
    match generate("0.1.97", &tools_like(TAG_PUSH)) {
        Err(error) => assert!(matches!(
            error.downcast::<GenerateError>().map(|error| *error),
            Ok(GenerateError::ConfigKeyHelperTooOld {
                first: (0, 1, 98),
                ..
            })
        )),
        Ok(_) => return Err("an old helper was accepted".into()),
    }
    assert!(generate(RELEASE_HELPER_FLOOR, &tools_like("")).is_ok());
    Ok(())
}

#[test]
fn tag_push_is_refused_when_release_plz_still_releases_a_package() -> TestResult {
    let config = "family_tag = \"family-v{{ version }}\"\nfamily_trigger = \"tag_push\"\nroots = [\".\", \"tools\"]\n[[binaries]]\npackage = \"app\"\n";
    let error = refused_releasing(config, true)?;
    assert!(
        matches!(
            error,
            GenerateError::Release(ReleaseError::Family(
                FamilyError::TagPushWithReleasedPackage { .. }
            ))
        ),
        "{error}"
    );
    Ok(())
}

pub(crate) fn tag_push_view(helper: &str, private: bool) -> Result<RepoView, GenerateError> {
    let config = "family_tag = \"family-v{{ version }}\"\nfamily_trigger = \"tag_push\"\n[[binaries]]\npackage = \"app\"\nplatforms = [\"linux-x64\"]\n";
    let mut view =
        release_view(&[APP], Some(config)).map_err(|_| GenerateError::HelperNotPinned)?;
    view.files.insert(
        RepoPath::new("release-plz.toml").unwrap_or_else(|e| unreachable!("{e}")),
        format!("{}release = false\n", release_plz(&APP)).into_bytes(),
    );
    let section = if private { section_at(helper) } else { "" };
    view.files.insert(
        CONFIG_PATH,
        format!("full_run = \"off\"\n{section}").into_bytes(),
    );
    view.files
        .insert(LOCK_PATH, LOCK.replace("0.1.81", helper).into_bytes());
    Ok(view)
}

pub(crate) fn tag_push_with_private_sources(
    helper: &str,
    private: bool,
) -> Result<BTreeMap<RepoPath, String>, GenerateError> {
    expected_files(&tag_push_view(helper, private)?)
}

#[test]
fn a_tag_push_workflow_below_the_preflight_app_floor_is_still_accepted() -> TestResult {
    for helper in ["0.1.114", "0.1.124", "0.1.125"] {
        let accepted = tag_push_view(helper, false).and_then(|view| expected_files(&view));
        assert!(accepted.is_ok(), "{helper}: {:?}", accepted.err());
    }
    Ok(())
}

#[test]
fn a_release_plz_workflow_below_the_preflight_app_floor_names_the_required_helper()
-> TestResult {
    for helper in ["0.1.142", "0.1.143"] {
        let mut view = release_view(&[APP], Some("roots = [\".\"]\n"))?;
        view.files
            .insert(LOCK_PATH, LOCK.replace("0.1.81", helper).into_bytes());
        let rendered = expected_files(&view);
        if helper == "0.1.142" {
            let refused = rendered.err();
            assert!(
                matches!(&refused, Some(GenerateError::PreflightAppHelperTooOld(found)) if found.to_string() == helper),
                "{helper}: {refused:?}"
            );
            let message = refused.map_or_default(|error| error.to_string());
            assert!(message.contains("0.1.143"), "{message}");
        } else {
            assert!(rendered.is_ok(), "{:?}", rendered.err());
        }
    }
    Ok(())
}

#[test]
fn tag_push_with_private_sources_needs_a_helper_that_mints_the_release_token() {
    assert_eq!(
        tag_push_with_private_sources("0.1.111", true).map(|_| ()),
        Err(GenerateError::PrivateSourcesHelperTooOld(
            HelperVersion::new("0.1.111").unwrap_or_else(|e| unreachable!("{e}"))
        ))
    );
    assert_eq!(
        tag_push_with_private_sources(RELEASE_HELPER_FLOOR, true).map(|_| ()),
        Ok(())
    );
}
