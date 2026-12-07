// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;

use crate::homebrew_update::cli_server::{
    Routes, Run, add_recorded_taskrock_files, add_world, start, text,
};
use crate::homebrew_update::world::{TASKROCK_IDENTITY, World, document, platforms};

use super::fixture::{FORMULA, Harness, Scene, base_files};

fn generated_candidate(name: &str) -> (World, String) {
    let world = World::taskrock();
    let mut routes = Routes::new();
    add_world(&mut routes, &world);
    add_recorded_taskrock_files(&mut routes);
    let server = start(routes);
    let update = Run::new(name, &document(TASKROCK_IDENTITY, &platforms("taskrock")));
    let output = update.go_to_candidate(&server, &["--formula", "taskrock", "--tag", "v0.4.1"]);
    assert!(output.status.success(), "{}", text(&output));
    let candidate = update
        .candidate_formula("taskrock")
        .unwrap_or_else(|| unreachable!("update wrote a candidate formula"));
    (world, candidate)
}

#[test]
fn cli_homebrew_update_candidate_is_verified_after_becoming_a_pull_request_merge()
-> Result<(), Box<dyn std::error::Error>> {
    let (world, candidate) = generated_candidate("interop-verified");
    let harness = Harness::new("interop-verified", &[&world]);
    let scene = Scene::merged("interop-verified", &base_files(None), |repo| {
        repo.write(FORMULA, &candidate);
    });

    let output = harness.verify(&scene, "taskrock");

    assert!(
        output.status.success(),
        "{}",
        super::cli_verified::text(&output)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "taskrock: verified 0.4.1\n"
    );
    assert_eq!(fs::read(scene.root().join(FORMULA))?, candidate.as_bytes());
    Ok(())
}

#[test]
fn cli_homebrew_verify_refuses_a_one_byte_change_to_the_update_candidate() {
    let (world, candidate) = generated_candidate("interop-tampered");
    let harness = Harness::new("interop-tampered", &[&world]);
    let mut tampered = candidate.into_bytes();
    tampered[0] ^= 1;
    let tampered = String::from_utf8(tampered).unwrap_or_else(|e| unreachable!("UTF-8: {e}"));
    let scene = Scene::merged("interop-tampered", &base_files(None), |repo| {
        repo.write(FORMULA, &tampered);
    });

    let output = harness.verify(&scene, "taskrock");

    assert_eq!(
        output.status.code(),
        Some(1),
        "{}",
        super::cli_verified::text(&output)
    );
    assert!(
        super::cli_verified::text(&output).contains("differs"),
        "{}",
        super::cli_verified::text(&output)
    );
    harness.nothing_written();
}
