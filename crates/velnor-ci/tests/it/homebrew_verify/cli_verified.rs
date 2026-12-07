// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::process::Output;

use super::edited_newer;
use super::fixture::{
    CONFIG_PATH, FORMULA, Harness, Scene, VELNOR_GEN_IDENTITY, WORKFLOW, base_files, named_config,
    newer, older, taskrock_named, two_formula_config, with_packages,
};
use crate::homebrew_update::world::{TASKROCK_IDENTITY, World};

pub(super) fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn listing(path: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(path)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn cli_a_verified_formula_is_staged_reported_and_recorded_in_the_lower_case_tap() {
    let world = World::taskrock();
    let mut harness = Harness::new("verified", &[&world]);
    "Acme/homebrew-Tools".clone_into(&mut harness.repository);
    let head = newer().replace("tailrocks/tap/taskrock", "Acme/Tools/taskrock");
    let scene = Scene::merged("verified", &base_files(Some(&older())), |repo| {
        repo.write(FORMULA, &head);
    });
    let output = harness.verify(&scene, "taskrock");
    assert!(output.status.success(), "{}", text(&output));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "taskrock: verified 0.4.1\n"
    );
    let record = harness.record();
    assert_eq!(
        harness.outputs(),
        format!(
            "formula-taskrock=changed\ntap=acme/tools\ntap_dir=acme/homebrew-tools\ndetect_record={}\n",
            record.display()
        )
    );
    assert_eq!(
        harness.staged("acme/homebrew-tools", "taskrock"),
        Some(head)
    );
    let staged = harness
        .taps()
        .join("acme/homebrew-tools/Formula/taskrock.rb");
    let metadata = fs::symlink_metadata(&staged).unwrap_or_else(|e| unreachable!("{e}"));
    assert!(metadata.is_file());
    assert_eq!(metadata.permissions().mode() & 0o777, 0o644);
    let record_info = fs::symlink_metadata(&record).unwrap_or_else(|e| unreachable!("{e}"));
    assert!(record_info.is_file());
    assert_eq!(record_info.permissions().mode() & 0o777, 0o644);
    assert_eq!(harness.attestations(), 4);
    let rows: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&record).unwrap_or_default())
            .unwrap_or_else(|e| unreachable!("{e}"));
    let rows = rows.as_array().unwrap_or_else(|| unreachable!("an array"));
    assert_eq!(rows.len(), 4);
    assert!(rows.iter().all(|row| row["tag"].is_null()));
    assert!(rows.iter().all(|row| row["expected"] == "0.4.1"));
}

#[test]
fn cli_rejects_a_detect_record_outside_runner_temp() {
    let world = World::taskrock();
    let harness = Harness::new("record-outside-runner-temp", &[&world]);
    let scene = Scene::merged(
        "record-outside-runner-temp",
        &base_files(Some(&older())),
        |repo| {
            repo.write(FORMULA, &newer());
        },
    );
    let outside = harness.root().join("outside.json");
    let output = harness
        .command(
            &scene,
            &[
                "--gated=taskrock",
                "--detect-record",
                &outside.to_string_lossy(),
            ],
        )
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(output.status.code(), Some(1), "{}", text(&output));
    assert!(!outside.exists());
}

#[test]
fn cli_rejects_detect_record_paths_containing_parent_components() {
    let world = World::taskrock();
    let harness = Harness::new("record-parent-component", &[&world]);
    let scene = Scene::merged(
        "record-parent-component",
        &base_files(Some(&older())),
        |repo| {
            repo.write(FORMULA, &newer());
        },
    );
    let absolute = harness.runner_temp().join("../absolute-escape.json");
    let relative = "../relative-escape-record.json";
    for (path, escaped) in [
        (
            absolute.to_string_lossy().into_owned(),
            harness.root().join("absolute-escape.json"),
        ),
        (
            relative.to_owned(),
            scene
                .root()
                .parent()
                .unwrap_or_else(|| unreachable!())
                .join("relative-escape-record.json"),
        ),
    ] {
        let output = harness
            .command(&scene, &["--gated=taskrock", "--detect-record", &path])
            .output()
            .unwrap_or_else(|e| unreachable!("{e}"));
        assert_eq!(output.status.code(), Some(1), "{}", text(&output));
        assert!(!escaped.exists());
    }
}

#[test]
fn cli_rejects_a_detect_record_parent_replaced_with_a_symlink_to_outside_runner_temp() {
    let world = World::taskrock();
    let harness = Harness::new("record-symlink-parent", &[&world]);
    let scene = Scene::merged(
        "record-symlink-parent",
        &base_files(Some(&older())),
        |repo| {
            repo.write(FORMULA, &newer());
        },
    );
    let outside = harness.root().join("outside-records");
    fs::create_dir_all(&outside).unwrap_or_else(|e| unreachable!("{e}"));
    let checked_parent = harness.runner_temp().join("checked-parent");
    fs::create_dir(&checked_parent).unwrap_or_else(|e| unreachable!("{e}"));
    let held_parent = harness.runner_temp().join("held-parent");
    fs::rename(&checked_parent, &held_parent).unwrap_or_else(|e| unreachable!("{e}"));
    symlink(&outside, &checked_parent).unwrap_or_else(|e| unreachable!("{e}"));
    let path = format!("{}/record.json", checked_parent.display());
    let output = harness
        .command(&scene, &["--gated=taskrock", "--detect-record", &path])
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(output.status.code(), Some(1), "{}", text(&output));
    assert!(!outside.join("record.json").exists());
}

#[test]
fn cli_refuses_to_write_a_detect_record_when_runner_temp_is_unset() {
    let world = World::taskrock();
    let harness = Harness::new("record-no-runner-temp", &[&world]);
    let scene = Scene::merged(
        "record-no-runner-temp",
        &base_files(Some(&older())),
        |repo| {
            repo.write(FORMULA, &newer());
        },
    );
    let record = harness.record();
    let output = harness
        .command(
            &scene,
            &[
                "--gated=taskrock",
                "--detect-record",
                &record.to_string_lossy(),
            ],
        )
        .env_remove("RUNNER_TEMP")
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(output.status.code(), Some(1), "{}", text(&output));
    assert!(!record.exists());
}

#[test]
fn cli_rejects_a_symlink_detect_record_destination_with_trailing_slash() {
    let world = World::taskrock();
    let harness = Harness::new("record-symlink", &[&world]);
    let scene = Scene::merged("record-symlink", &base_files(Some(&older())), |repo| {
        repo.write(FORMULA, &newer());
    });
    let target = harness.runner_temp().join("target.json");
    fs::write(&target, "preserve").unwrap_or_else(|e| unreachable!("{e}"));
    let record = harness.record();
    symlink(&target, &record).unwrap_or_else(|e| unreachable!("{e}"));
    let path = format!("{}/", record.display());
    let output = harness
        .command(&scene, &["--gated=taskrock", "--detect-record", &path])
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(output.status.code(), Some(1), "{}", text(&output));
    assert_eq!(fs::read_to_string(&target).unwrap_or_default(), "preserve");
}

#[test]
fn cli_accepts_the_workflow_detect_record_path_under_runner_temp() {
    let world = World::taskrock();
    let harness = Harness::new("record-workflow-path", &[&world]);
    let scene = Scene::merged(
        "record-workflow-path",
        &base_files(Some(&older())),
        |repo| {
            repo.write(FORMULA, &newer());
        },
    );
    let output = harness.verify(&scene, "taskrock");
    assert!(output.status.success(), "{}", text(&output));
    assert!(harness.record().is_file());
    assert!(
        harness
            .outputs()
            .contains(&format!("detect_record={}\n", harness.record().display()))
    );
}

#[test]
fn cli_a_formula_named_tap_keeps_the_formula_output_and_the_tap_output() {
    let world = taskrock_named("tap");
    let harness = Harness::new("named-tap", &[&world]);
    let base = [
        (CONFIG_PATH, named_config("tap")),
        (WORKFLOW, "name: check\n".to_owned()),
        ("README.md", "tap\n".to_owned()),
    ];
    let head = world.updated_text();
    let scene = Scene::merged("named-tap", &base, |repo| {
        repo.write("Formula/tap.rb", &head);
    });
    let output = harness.verify(&scene, "tap");
    assert!(output.status.success(), "{}", text(&output));
    let written = harness.outputs();
    assert!(written.contains("formula-tap=changed\n"), "{written}");
    assert!(written.contains("\ntap=tailrocks/tap\n"), "{written}");
}

#[test]
fn cli_only_the_changed_formula_contributes_linux_packages() {
    let (taskrock, velnor_gen) = (World::taskrock(), World::velnor_gen());
    let harness = Harness::new("packages", &[&taskrock, &velnor_gen]);
    let config = two_formula_config(
        &with_packages(TASKROCK_IDENTITY, &["libssl-dev"]),
        &with_packages(VELNOR_GEN_IDENTITY, &["zlib1g-dev"]),
    );
    let base = [
        (CONFIG_PATH, config),
        (WORKFLOW, "name: check\n".to_owned()),
    ];
    let scene = Scene::merged("packages", &base, |repo| {
        repo.write(FORMULA, &newer());
    });
    let output = harness.verify(&scene, "taskrock,velnor-gen");
    assert!(output.status.success(), "{}", text(&output));
    let written = harness.outputs();
    assert!(written.contains("linux_packages=libssl-dev\n"), "{written}");
    assert!(!written.contains("zlib1g-dev"), "{written}");
    assert!(!written.contains("formula-velnor-gen"), "{written}");
}

#[test]
fn cli_a_failing_formula_does_not_stop_the_others_and_nothing_is_written() {
    let (taskrock, velnor_gen) = (World::taskrock(), World::velnor_gen());
    let harness = Harness::new("one-fails", &[&taskrock, &velnor_gen]);
    let base = [
        (
            CONFIG_PATH,
            two_formula_config(TASKROCK_IDENTITY, VELNOR_GEN_IDENTITY),
        ),
        (WORKFLOW, "name: check\n".to_owned()),
    ];
    let good = velnor_gen.expected("velnor-gen");
    let scene = Scene::merged("one-fails", &base, |repo| {
        repo.write_all(&[(FORMULA, &edited_newer()), ("Formula/velnor-gen.rb", &good)]);
    });
    let output = harness.verify(&scene, "taskrock,velnor-gen");
    assert_eq!(output.status.code(), Some(1), "{}", text(&output));
    assert!(text(&output).contains("taskrock"));
    let requests = harness.server.requests();
    for release in [
        "/repos/tailrocks/taskrock/releases/tags/v0.4.1",
        "/repos/tailrocks/velnor-new/releases/tags/tools-v0.1.118",
    ] {
        assert!(
            requests.iter().any(|request| request == release),
            "{release}"
        );
    }
    harness.nothing_written();
}

#[test]
fn cli_a_checkout_that_is_not_a_pull_request_merge_commit_is_refused() {
    let world = World::taskrock();
    let harness = Harness::new("single-parent", &[&world]);
    let scene = Scene::single_parent("single-parent", &base_files(Some(&newer())));
    let output = harness.verify(&scene, "taskrock");
    assert_eq!(output.status.code(), Some(1));
    assert!(text(&output).contains("merge commit"), "{}", text(&output));
    harness.nothing_written();
}

#[test]
fn cli_no_git_child_sees_the_token() {
    let world = World::taskrock();
    let harness = Harness::new("git-env", &[&world]);
    let scene = Scene::merged("git-env", &base_files(Some(&older())), |repo| {
        repo.write(FORMULA, &newer());
    });
    let output = harness.verify(&scene, "taskrock");
    assert!(output.status.success(), "{}", text(&output));
    let log = harness.git_log();
    assert!(log.contains("call\n"));
    assert!(log.contains("github_token:unset\n"));
    assert!(!log.contains("recorded-token"));
    assert!(log.contains("arg:--ignore-submodules=none\n"));
    assert!(log.contains("arg:core.hooksPath=/dev/null\n"));
}

#[test]
fn cli_staging_holds_only_the_verified_bytes_replaces_a_stale_stage_and_refuses_a_tap_that_exists()
{
    let world = World::taskrock();
    let harness = Harness::new("staging", &[&world]);
    let mut base = base_files(Some(&older()));
    base.push((
        "tap_migrations.json",
        "{\"other\":\"acme/tap\"}\n".to_owned(),
    ));
    base.push((
        "Formula/a/other.rb",
        "class Other < Formula\nend\n".to_owned(),
    ));
    let scene = Scene::merged("staging", &base, |repo| {
        repo.write(FORMULA, &newer());
    });
    let stale = harness.taps().join("tailrocks/.velnor-stage-homebrew-tap");
    fs::create_dir_all(&stale).unwrap_or_else(|e| unreachable!("{e}"));
    fs::write(stale.join("junk"), "junk").unwrap_or_else(|e| unreachable!("{e}"));
    let first = harness.verify(&scene, "taskrock");
    assert!(first.status.success(), "{}", text(&first));
    let tap = harness.taps().join("tailrocks/homebrew-tap");
    assert_eq!(listing(&tap), ["Formula"]);
    assert_eq!(listing(&tap.join("Formula")), ["taskrock.rb"]);
    assert_eq!(listing(&harness.taps().join("tailrocks")), ["homebrew-tap"]);
    let written = harness.outputs();
    let second = harness.verify(&scene, "taskrock");
    assert_eq!(second.status.code(), Some(1), "{}", text(&second));
    assert_eq!(harness.outputs(), written);
    assert_eq!(
        harness.staged("tailrocks/homebrew-tap", "taskrock"),
        Some(newer())
    );
}
