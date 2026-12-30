// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use crate::release_family_fixture::generate;
use crate::release_fixture::{APP_MINT_FLOOR, jobs, steps};
use crate::release_yml_binaries::{job, runs};
use crate::yaml_tree::Node;

type TestResult = Result<(), Box<dyn Error>>;

pub(crate) const OPTIONAL_HELPER: &str = APP_MINT_FLOOR;
pub(crate) const HEAD: &str = "family_tag = \"tools-v{{ version }}\"\nroots = [\".\", \"tools\"]\nchecksums_file = \"BINARY-SHA256SUMS\"\ncommit_file = true\nattest = true\n";
pub(crate) const BINARY: &str = "[[binaries]]\npackage = \"app\"\nsmoke = true\nplatforms = [\"linux-x64\", \"linux-arm64\", \"macos-arm64\"]\noptional_platforms = [\"macos-arm64\"]\n[[binaries]]\npackage = \"tools\"\nsmoke = true\nplatforms = [\"linux-x64\", \"linux-arm64\", \"macos-arm64\"]\noptional_platforms = [\"macos-arm64\"]\n";
pub(crate) const APP_MACOS: &str = "app-aarch64-apple-darwin.tar.gz";
const TOOLS_MACOS: &str = "tools-aarch64-apple-darwin.tar.gz";

pub(crate) fn config() -> String {
    format!("{HEAD}{BINARY}")
}

pub(crate) fn rendered() -> Result<Node, Box<dyn Error>> {
    Ok(generate(OPTIONAL_HELPER, &config())?.1)
}

fn needs(job: &Node) -> Vec<&str> {
    job.get("needs").map_or_else(Vec::new, Node::texts)
}

fn condition(job: &Node) -> &str {
    job.get("if").and_then(Node::text).unwrap_or("")
}

fn step_named<'a>(job: &'a Node, name: &str) -> Result<&'a Node, Box<dyn Error>> {
    job.get("steps")
        .map_or(&[][..], Node::items)
        .iter()
        .find(|step| step.get("name").and_then(Node::text) == Some(name))
        .ok_or_else(|| format!("no step {name}").into())
}

fn continues(step: &Node) -> bool {
    step.get("continue-on-error").and_then(Node::text) == Some("true")
}

#[test]
fn every_job_of_an_optional_release_is_bound_to_the_scheduled_commit() -> TestResult {
    let tree = rendered()?;
    for (id, member) in jobs(&tree)? {
        let condition = condition(member);
        assert!(
            condition.contains("github.event.workflow_run.head_sha == github.sha"),
            "{id}: {condition}"
        );
    }
    Ok(())
}

#[test]
fn an_optional_build_cannot_fail_the_run_and_a_required_one_still_can() -> TestResult {
    let tree = rendered()?;
    for id in ["build-app-macos-arm64", "build-tools-macos-arm64"] {
        let build = job(&tree, id)?;
        assert_eq!(
            build.get("runs-on").and_then(Node::text),
            Some(velnor_model::ReleaseRunners::BelowHelperGate.build(velnor_model::RunnerArch::X64))
        );
        assert_eq!(
            build.get("continue-on-error").and_then(Node::text),
            Some("true"),
            "{id}"
        );
    }
    for id in ["build-app-linux-x64", "build-tools-linux-arm64"] {
        assert!(job(&tree, id)?.get("continue-on-error").is_none(), "{id}");
    }
    Ok(())
}

#[test]
fn the_checksums_wait_for_every_build_and_need_every_required_one_to_succeed() -> TestResult {
    let tree = rendered()?;
    let sums = job(&tree, "sums-family")?;
    assert!(needs(sums).contains(&"build-tools-macos-arm64"));
    let condition = condition(sums);
    assert!(condition.starts_with("${{ !cancelled() && "), "{condition}");
    assert!(!condition.contains("always()"), "{condition}");
    for required in [
        "gate",
        "family",
        "build-app-linux-x64",
        "build-app-linux-arm64",
        "build-tools-linux-x64",
        "build-tools-linux-arm64",
    ] {
        assert!(
            condition.contains(&format!("needs.{required}.result == 'success'")),
            "{required}: {condition}"
        );
    }
    assert!(!condition.contains("macos"), "{condition}");
    assert!(condition.contains("needs.gate.outputs.ready == 'true'"));
    Ok(())
}

#[test]
fn the_publish_chain_stays_behind_the_checksums_and_needs_no_optional_build() -> TestResult {
    let tree = rendered()?;
    for id in ["verify-family", "publish-family"] {
        let later = job(&tree, id)?;
        assert!(!condition(later).contains("always()"), "{id}");
        assert!(
            needs(later).iter().all(|need| !need.contains("macos")),
            "{id}"
        );
    }
    assert!(needs(job(&tree, "publish-family")?).contains(&"verify-family"));
    assert!(needs(job(&tree, "verify-family")?).contains(&"sums-family"));
    Ok(())
}

#[test]
fn the_downloads_of_an_optional_artifact_may_fail_and_the_required_ones_may_not() -> TestResult {
    let tree = rendered()?;
    for id in ["sums-family", "verify-family", "publish-family"] {
        let later = job(&tree, id)?;
        for name in ["app-macos-arm64", "tools-macos-arm64"] {
            assert!(
                continues(step_named(later, &format!("Download {name}"))?),
                "{id} {name}"
            );
        }
        for name in ["app-linux-x64", "tools-linux-arm64"] {
            assert!(
                !continues(step_named(later, &format!("Download {name}"))?),
                "{id} {name}"
            );
        }
    }
    Ok(())
}

#[test]
fn the_checksums_list_an_optional_file_only_when_it_exists() -> TestResult {
    let tree = rendered()?;
    let sums = job(&tree, "sums-family")?;
    let required: Vec<&str> = runs(sums)
        .into_iter()
        .filter(|run| run.contains(" > SHA256SUMS"))
        .collect();
    assert_eq!(required.len(), 1);
    for run in &required {
        assert!(
            run.starts_with("sha256sum ") && run.contains("app-x86_64-unknown-linux-musl.tar.gz"),
            "{run}"
        );
        assert!(!run.contains("apple-darwin"), "{run}");
    }
    for file in [APP_MACOS, TOOLS_MACOS] {
        let step = step_named(sums, &format!("Add {file} to SHA256SUMS"))?;
        let text = step.get("if").and_then(Node::text).unwrap_or("");
        assert!(
            text.contains(&format!("hashFiles('dist/{file}') != ''")),
            "{text}"
        );
        let run = step.get("run").and_then(Node::text).unwrap_or("");
        assert!(run.ends_with(&format!("{file} >> SHA256SUMS")), "{run}");
    }
    Ok(())
}

#[test]
fn the_member_digests_unpack_and_list_an_optional_archive_only_when_it_exists() -> TestResult {
    let tree = rendered()?;
    let sums = job(&tree, "sums-family")?;
    let unpack = step_named(sums, &format!("Unpack {APP_MACOS}"))?;
    assert!(
        unpack
            .get("if")
            .and_then(Node::text)
            .is_some_and(|text| text.contains(&format!("hashFiles('dist/{APP_MACOS}') != ''")))
    );
    let required = step_named(sums, "Write BINARY-SHA256SUMS")?;
    let run = required.get("run").and_then(Node::text).unwrap_or("");
    assert!(run.contains("linux-musl.tar.gz/app"), "{run}");
    assert!(!run.contains("apple-darwin"), "{run}");
    let added = step_named(sums, &format!("Add {APP_MACOS} to BINARY-SHA256SUMS"))?;
    let run = added.get("run").and_then(Node::text).unwrap_or("");
    assert!(run.contains(">> ../dist/BINARY-SHA256SUMS"), "{run}");
    let unpack_linux = step_named(sums, "Unpack app-x86_64-unknown-linux-musl.tar.gz")?;
    assert!(unpack_linux.get("if").is_none());
    Ok(())
}

#[test]
fn the_helper_verifies_an_optional_file_that_the_checksums_list_and_a_required_one_directly()
-> TestResult {
    let tree = rendered()?;
    let verify = job(&tree, "verify-family")?;
    for file in [APP_MACOS, TOOLS_MACOS] {
        let step = step_named(verify, &format!("Verify the build provenance of {file}"))?;
        let run = step.get("run").and_then(Node::text).unwrap_or("");
        assert!(
            run.starts_with(&format!(
                "velnor-ci release verify-listed --dir=dist --file={file} -- "
            )),
            "{run}"
        );
        assert!(
            run.contains(&format!(
                "-- \"$RUNNER_TEMP/gh_2.104.0_linux_amd64/bin/gh\" attestation verify dist/{file} "
            )),
            "{run}"
        );
    }
    let required = step_named(
        verify,
        "Verify the build provenance of app-x86_64-unknown-linux-musl.tar.gz",
    )?;
    assert!(required.get("if").is_none());
    let run = required.get("run").and_then(Node::text).unwrap_or("");
    assert!(!run.contains("verify-listed"), "{run}");
    assert!(
        run.starts_with(
            "\"$RUNNER_TEMP/gh_2.104.0_linux_amd64/bin/gh\" attestation verify dist/app-x86_64-unknown-linux-musl.tar.gz "
        ),
        "{run}"
    );
    for name in [
        "Download gh",
        "Write the gh digest",
        "Verify the gh digest",
        "Unpack gh",
    ] {
        let count = steps(verify)
            .iter()
            .filter(|step| step.get("name").and_then(Node::text) == Some(name))
            .count();
        assert_eq!(count, 1, "{name}");
    }
    let digest = steps(verify)
        .iter()
        .position(|step| step.get("name").and_then(Node::text) == Some("Verify the gh digest"))
        .ok_or("no digest step")?;
    let first_verify = steps(verify)
        .iter()
        .position(|step| {
            step.get("name")
                .and_then(Node::text)
                .is_some_and(|name| name.starts_with("Verify the build provenance of "))
        })
        .ok_or("no verification step")?;
    assert!(digest < first_verify, "the gh digest is checked first");
    for run in runs(verify) {
        assert!(!run.contains("mise"), "{run}");
        assert!(!run.contains("gh@"), "{run}");
    }
    assert!(
        step_named(verify, &format!("Install velnor-ci {OPTIONAL_HELPER}")).is_ok(),
        "the verify job installs the helper"
    );
    Ok(())
}

#[test]
fn the_publish_names_an_optional_file_as_optional() -> TestResult {
    let tree = rendered()?;
    let command = runs(job(&tree, "publish-family")?)
        .into_iter()
        .find(|run| run.starts_with("velnor-ci release publish"))
        .ok_or("no publish")?;
    assert!(
        command.contains(&format!("--optional-asset={APP_MACOS}")),
        "{command}"
    );
    assert!(
        command.contains(&format!("--optional-asset={TOOLS_MACOS}")),
        "{command}"
    );
    let positional: Vec<&str> = command
        .split(' ')
        .filter(|word| word.ends_with(".tar.gz") && !word.starts_with("--"))
        .collect();
    assert!(positional.contains(&"app-x86_64-unknown-linux-musl.tar.gz"));
    assert!(!positional.iter().any(|word| word.contains("apple-darwin")));
    Ok(())
}

#[test]
fn no_run_step_of_the_release_holds_shell_logic_for_an_optional_file() -> TestResult {
    let tree = rendered()?;
    for id in ["sums-family", "verify-family", "publish-family"] {
        for run in runs(job(&tree, id)?) {
            for logic in ["$(", "; ", "&& ", " | ", "for ", "if "] {
                assert!(
                    !run.contains(logic) || run.contains("RUNNER_TEMP"),
                    "{id}: {run}"
                );
            }
        }
    }
    Ok(())
}

#[test]
fn a_release_without_optional_platforms_renders_none_of_it() -> TestResult {
    let plain = config().replace("optional_platforms = [\"macos-arm64\"]\n", "");
    let (text, _) = generate(OPTIONAL_HELPER, &plain)?;
    let revokes = text.matches("velnor-ci revoke-token").count();
    assert_eq!(text.matches("continue-on-error").count(), revokes);
    assert_eq!(text.matches("always()").count(), revokes);
    assert!(!text.contains("--optional-asset"));
    Ok(())
}
