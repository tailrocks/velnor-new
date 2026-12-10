// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::os::unix::fs::symlink;

use super::cli_verified::text;
use super::fixture::{FORMULA, Harness, Scene, base_files, newer, older};
use crate::homebrew_update::world::World;

#[test]
fn cli_refuses_to_stage_verified_formulas_through_a_symlinked_tap() {
    let world = World::taskrock();
    let harness = Harness::new("symlinked-tap", &[&world]);
    let scene = Scene::merged("symlinked-tap", &base_files(Some(&older())), |repo| {
        repo.write(FORMULA, &newer());
    });
    let outside = harness.root().join("outside-tap");
    fs::create_dir(&outside).unwrap_or_else(|error| unreachable!("{error}"));
    let destination = harness.taps().join("tailrocks/homebrew-tap");
    fs::create_dir_all(
        destination
            .parent()
            .unwrap_or_else(|| unreachable!("parent")),
    )
    .unwrap_or_else(|error| unreachable!("{error}"));
    symlink(&outside, &destination).unwrap_or_else(|error| unreachable!("{error}"));
    let output = harness.verify(&scene, "taskrock");
    assert_eq!(output.status.code(), Some(1), "{}", text(&output));
    assert!(
        text(&output).contains("already exists"),
        "{}",
        text(&output)
    );
    assert!(
        fs::symlink_metadata(&destination)
            .unwrap_or_else(|error| unreachable!("{error}"))
            .file_type()
            .is_symlink()
    );
    assert!(!outside.join("Formula/taskrock.rb").exists());
    assert!(!harness.record().exists());
    assert_eq!(harness.outputs(), "");
}
