// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::error::Error;

use velnor_gen::expected_files;
use velnor_model::{RELEASE_WORKFLOW_PATH, RepoPath, RepoView};
use velnor_rust::{CONFIG_PATH, LOCK_PATH};

use super::{ONLY, edit, refused, release, self_hosted_image_repo};
use crate::facts::TestResult;
use crate::release_fixture::{APP, LOCK, release_view};
use crate::yaml_tree::document;

const CHECKED: &str = "sha256sum --check \"$RUNNER_TEMP/gh.sha256\"";
const PINNED: &str = "98cb101ad87dbbd3f6b2f2bfcbd43197ccd07643140121d8a9cfaa91eadbc24e";
const OWN_GH: &str = "\"$RUNNER_TEMP/gh_2.104.0_linux_amd64/bin/gh\" api ";

fn family() -> Result<RepoView, Box<dyn Error>> {
    let release_toml = "family_trigger = \"tag_push\"\nfamily_required_checks = false\nfamily_tag = \"app-v{{ version }}\"\n[[binaries]]\npackage = \"app\"\nplatforms = [\"linux-x64\"]\n";
    let release_plz = "[workspace]\ngit_tag_name = \"{{ package }}-v{{ version }}\"\ngit_release_draft = true\nrelease_always = false\nsemver_check = false\npr_branch_prefix = \"release-plz-app-\"\ngit_only = true\n\n[[package]]\nname = \"app\"\nrelease = false\n";
    let mut view = release_view(&[APP], Some(release_toml))?;
    view.files.insert(
        RepoPath::new("release-plz.toml")?,
        release_plz.as_bytes().to_vec(),
    );
    view.files.insert(
        CONFIG_PATH,
        format!("full_run = \"off\"\n{ONLY}").into_bytes(),
    );
    view.files
        .insert(LOCK_PATH, LOCK.replace("0.1.81", "0.1.129").into_bytes());
    Ok(view)
}

#[test]
fn a_moved_job_installs_a_pinned_gh_before_it_calls_gh() -> TestResult {
    let mut callers = BTreeSet::new();
    for view in [release("")?, family()?] {
        let mut files = expected_files(&view)?;
        let workflow = files.remove(&RELEASE_WORKFLOW_PATH).ok_or("no release.yml")?;
        for (id, job) in document(&workflow)?["jobs"].as_object().ok_or("no jobs")? {
            let runs: Vec<&str> = job["steps"]
                .as_array()
                .ok_or("no steps")?
                .iter()
                .map(|step| step["run"].as_str().unwrap_or_default())
                .collect();
            for (index, run) in runs.iter().enumerate() {
                if !run.contains("gh api") && !run.contains("/bin/gh\" api") {
                    continue;
                }
                assert!(run.starts_with(OWN_GH), "{id}: {run}");
                let before = &runs[..index];
                assert!(
                    before.iter().any(|run| run.contains(PINNED)) && before.contains(&CHECKED),
                    "{id} checks no gh digest before {run}"
                );
                callers.insert(id.clone());
            }
        }
    }
    for id in ["gate", "release-pr", "tag"] {
        assert!(callers.contains(id), "{id} not among {callers:?}");
    }
    Ok(())
}

#[test]
fn a_linux_x64_job_is_not_moved_onto_an_arm64_pool() -> TestResult {
    let mut view = release("")?;
    edit(
        &mut view,
        &CONFIG_PATH,
        "runner = 'ubuntu-26.04-scale-set'\n",
        "runner = 'ubuntu-26.04-arm-scale-set'\ncredential_runner = 'ubuntu-26.04-scale-set-release'\n",
    )?;
    let error = refused(&view)?.to_string();
    assert!(
        error.contains("ubuntu-26.04-arm-scale-set") && error.contains("x64"),
        "{error}"
    );
    Ok(())
}

#[test]
fn a_declared_os_keeps_a_linux_job_off_a_pool_with_a_custom_label() -> TestResult {
    let release_root = "runner = 'ubuntu-26.04-scale-set'\n";
    let image_root = "runner = \"ubuntu-26.04-scale-set\"\n";
    for (name, view, root) in [
        ("release.yml", release("")?, release_root),
        ("image.yml", self_hosted_image_repo()?, image_root),
    ] {
        for (os, accepted) in [("linux", true), ("windows", false), ("macos", false)] {
            let mut view = view.clone();
            let keys = format!(
                "runner = 'velnor-box'\nos = '{os}'\ncredential_runner = 'ubuntu-26.04-scale-set-release'\n"
            );
            edit(&mut view, &CONFIG_PATH, root, &keys)?;
            let outcome = expected_files(&view).map(drop).map_err(|e| e.to_string());
            if accepted {
                assert_eq!(outcome, Ok(()), "{name} {os}");
            } else {
                let error = outcome.err().ok_or(format!("{name} {os} was accepted"))?;
                assert!(
                    error.contains("velnor-box") && error.contains("x64"),
                    "{name} {os}: {error}"
                );
            }
        }
    }
    Ok(())
}

#[test]
fn a_custom_arm_or_mac_label_is_refused_for_either_pool() -> TestResult {
    let root = "runner = 'ubuntu-26.04-scale-set'\n";
    for label in ["pool-aarch64", "build-arm64", "my-mac-pool"] {
        let builds = format!("runner = '{label}'\ncredential_runner = 'ubuntu-26.04-scale-set-release'\n");
        let credentials = format!("runner = 'ubuntu-26.04-scale-set'\ncredential_runner = '{label}'\n");
        for keys in [builds, credentials] {
            let mut view = release("")?;
            edit(&mut view, &CONFIG_PATH, root, &keys)?;
            let error = refused(&view)?.to_string();
            assert!(
                error.contains(label) && error.contains("x64"),
                "{label}: {error}"
            );
        }
    }
    Ok(())
}
