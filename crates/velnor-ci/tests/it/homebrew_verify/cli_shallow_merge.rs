// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::process::Command;

use super::cli_verified::text;
use super::fixture::{FORMULA, Harness, Scene, base_files, newer, older};
use crate::homebrew_update::world::World;

#[test]
fn cli_verifies_a_divergent_merge_in_a_shallow_checkout_without_a_merge_base() {
    let world = World::taskrock();
    let mut harness = Harness::new("shallow-merge", &[&world]);
    let scene = Scene::merged("shallow-merge", &base_files(Some(&older())), |repo| {
        repo.write(FORMULA, &newer());
    });
    harness.write_event(&scene, "feature", "tailrocks/homebrew-tap");
    let checkout = harness.root().join("shallow-checkout");
    let source = format!("file://{}", scene.root().display());
    let clone = Command::new("git")
        .args(["clone", "--quiet", "--depth", "2", &source])
        .arg(&checkout)
        .output()
        .unwrap_or_else(|error| unreachable!("{error}"));
    assert!(clone.status.success(), "{}", text(&clone));
    let checkout_git = |args: &[&str]| {
        Command::new("git")
            .arg("-C")
            .arg(&checkout)
            .args(args)
            .output()
            .unwrap_or_else(|error| unreachable!("{error}"))
    };
    let (base, head) = scene.event_shas();
    let merge_base = checkout_git(&["merge-base", &base, &head]);
    assert!(!merge_base.status.success(), "{}", text(&merge_base));
    let output = harness
        .command(
            &scene,
            &[
                "--gated=taskrock",
                "--stage-taps-under",
                &harness.taps().to_string_lossy(),
                "--detect-record",
                &harness.record().to_string_lossy(),
            ],
        )
        .current_dir(&checkout)
        .output()
        .unwrap_or_else(|error| unreachable!("{error}"));
    assert!(output.status.success(), "{}", text(&output));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "taskrock: verified 0.4.1\n"
    );
    assert_eq!(
        harness.staged("tailrocks/homebrew-tap", "taskrock"),
        Some(newer())
    );
}
