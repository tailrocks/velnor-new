// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::error::Error;

use velnor_gen::{GenerateError, expected_files};
use velnor_model::RepoView;
use velnor_rust::CONFIG_PATH;

use super::{
    DECLARED, ONLY, PUBLISH, declared, edit, refused, release, runners_of, self_hosted_image_repo,
};
use crate::facts::TestResult;

const REGISTRY_JOBS: [&str; 3] = [
    "image-cluster-svc-publish",
    "image-cluster-svc-advance",
    "image-cluster-svc-promote",
];

fn image_with(from: &str, to: &str) -> Result<RepoView, Box<dyn Error>> {
    let mut view = self_hosted_image_repo()?;
    edit(&mut view, &CONFIG_PATH, from, to)?;
    Ok(view)
}

fn placed(
    view: &RepoView,
    workflow: &str,
    wanted: &[&str],
) -> Result<BTreeMap<String, String>, Box<dyn Error>> {
    let mut runners = runners_of(view, workflow)?;
    runners.retain(|job, _| wanted.contains(&job.as_str()));
    Ok(runners)
}

#[test]
fn a_written_hosted_label_is_refused_and_never_moved_to_the_pool() -> TestResult {
    let own = placed(&self_hosted_image_repo()?, "image.yml", &REGISTRY_JOBS)?;
    assert_eq!(
        own,
        REGISTRY_JOBS
            .map(|job| (job.to_owned(), PUBLISH.to_owned()))
            .into()
    );
    let publish = format!("publish_runner = \"{PUBLISH}\"");
    let check = "[[checks]]\nname = \"Lint\"\nrun = \"bash scripts/lint.sh\"\nruns_on = \"ubuntu-26.04\"\n";
    let mut accepted = Vec::new();
    for (key, view, workflow, wanted) in [
        (
            "image.publish_runner",
            image_with(&publish, "publish_runner = \"ubuntu-26.04\"")?,
            "image.yml",
            &REGISTRY_JOBS[..],
        ),
        (
            "image.control_runner",
            image_with(&publish, &format!("{publish}\ncontrol_runner = \"ubuntu-26.04\""))?,
            "image.yml",
            &["image-gate"][..],
        ),
        (
            "checks.runs_on",
            release(check)?,
            "release.yml",
            &["check-lint"][..],
        ),
    ] {
        match expected_files(&view) {
            Ok(_) => accepted.push((key, placed(&view, workflow, wanted)?)),
            Err(error) => {
                let error = error.to_string();
                assert!(error.contains(&format!("`{key}`")), "{key}: {error}");
            }
        }
    }
    assert_eq!(accepted, Vec::new());
    Ok(())
}

#[test]
fn a_github_macos_runner_spelling_counts_as_github_hosted() -> TestResult {
    for label in [
        "macos-14-xlarge",
        "macos-14-large",
        "macos-latest-xlarge",
        "xcode-27-xlarge",
        "xcode-27",
    ] {
        let mut view = release("")?;
        edit(
            &mut view,
            &CONFIG_PATH,
            "'ubuntu-26.04-scale-set'",
            &format!("'{label}'\nhosted = false"),
        )?;
        assert!(expected_files(&view).is_err(), "runner {label} was accepted");
        let workflow = DECLARED.replace(
            "runner = \"ubuntu-26.04-scale-set\"\n",
            &format!("runner = \"{label}\"\nhosted = false\n"),
        );
        assert!(
            expected_files(&declared(ONLY, &workflow)?).is_err(),
            "{label} was accepted"
        );
    }
    Ok(())
}

const LEAF: &str = "[[workflow]]\nfile = \"leaf\"\nname = \"Leaf\"\nrunner = \"ubuntu-26.04-scale-set\"\n\n[workflow.on]\nworkflow_call = true\n\n[[workflow.job]]\nid = \"build\"\ntimeout_minutes = 5\npermissions = { contents = \"read\" }\n\n[[workflow.job.step]]\nname = \"Build\"\nrun = \"echo ok\"\n\n";

fn caller(on: &str, uses: &str) -> String {
    format!(
        "{LEAF}[[workflow]]\nfile = \"caller\"\nname = \"Caller\"\nrunner = \"ubuntu-26.04-scale-set\"\n\n{on}\n\n[[workflow.job]]\nid = \"call\"\npermissions = {{ contents = \"read\" }}\nuses = \"{uses}\"\n"
    )
}

#[test]
fn a_reusable_call_the_generator_cannot_inspect_is_refused_on_every_non_pull_request_trigger()
-> TestResult {
    let pinned =
        "tailrocks/velnor-new/.github/workflows/x.yml@0123456789abcdef0123456789abcdef01234567";
    for on in [
        "[workflow.on.push]\nbranches = [\"main\"]",
        "[workflow.on.workflow_dispatch]",
        "[workflow.on]\nschedule = [\"23 4 * * 1\"]",
    ] {
        for uses in ["./.github/workflows/hand-written.yml", pinned] {
            let error = refused(&declared(ONLY, &caller(on, uses))?)?;
            assert!(
                matches!(&error, GenerateError::ReusableCallRefused { job, .. } if job == "call"),
                "{on} {uses}: {error}"
            );
        }
        expected_files(&declared(ONLY, &caller(on, "leaf"))?)?;
    }
    Ok(())
}
