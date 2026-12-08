// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::os::unix::fs::symlink;

use super::cli_verified::text;
use super::fixture::{FORMULA, Harness, Scene, base_files, newer, older};
use crate::homebrew_update::world::World;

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
