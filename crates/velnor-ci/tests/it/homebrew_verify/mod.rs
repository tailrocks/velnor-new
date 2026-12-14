// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::process::Command;

use velnor_ci::homebrew_verify::{HomebrewVerifyError, verify_formula};
use velnor_release::ReleaseTarget;

mod cask;
mod cli_check_detected;
mod cli_detect_record;
mod cli_formula_kinds;
mod cli_head_config;
mod cli_preview;
mod cli_refusals;
mod cli_refusals_head;
mod cli_resolver;
mod cli_shallow_merge;
mod cli_tap_symlink;
mod cli_verified;
mod event;
mod fixture;
mod rules;
mod rules_paths;
mod update_interop;

use self::fixture::{
    CONFIG_PATH, FORMULA, Harness, Scene, WORKFLOW, base_files, newer, older, taskrock_config,
};
use crate::homebrew_update::fakes::FakeVerifier;
use crate::homebrew_update::world::{World, sha256_hex};

fn edited_newer() -> String {
    let world = World::taskrock();
    let sha = sha256_hex(&world.bodies[&world.id_of(ReleaseTarget::LinuxX64)]);
    newer().replacen(&sha, &"f".repeat(64), 1)
}

#[test]
fn a_hand_edited_formula_is_refused() {
    let world = World::taskrock();
    let refused = verify_formula(
        &world.formula,
        &world.tap,
        Some(&older()),
        &edited_newer(),
        &world.source(),
        &FakeVerifier::default(),
    );
    assert!(matches!(refused, Err(HomebrewVerifyError::Differs { .. })));
    let accepted = verify_formula(
        &world.formula,
        &world.tap,
        Some(&older()),
        &newer(),
        &world.source(),
        &FakeVerifier::default(),
    );
    assert!(accepted.is_ok());
}

#[test]
fn cli_never_invokes_brew() {
    let world = World::taskrock();
    let harness = Harness::new("never-brew", &[&world]);
    let marker = harness.root().join("brew-was-run");
    harness.install(
        "brew",
        &format!("#!/bin/sh\n: > '{}'\n", marker.to_string_lossy()),
    );
    let verified = Scene::merged("never-brew-ok", &base_files(Some(&older())), |repo| {
        repo.write(FORMULA, &newer());
    });
    let output = harness.verify(&verified, "taskrock");
    assert!(output.status.success(), "{}", cli_verified::text(&output));
    assert!(!marker.exists());
    let tampered = Scene::merged("never-brew-edited", &base_files(Some(&older())), |repo| {
        repo.write(FORMULA, &edited_newer());
    });
    let output = harness.verify(&tampered, "taskrock");
    assert_eq!(output.status.code(), Some(1));
    assert!(!marker.exists());
}

#[test]
fn cli_first_setup_without_a_base_config() {
    let world = World::taskrock();
    let harness = Harness::new("first-setup", &[&world]);
    let base = [
        ("LICENSE", "licence\n".to_owned()),
        ("README.md", "tap\n".to_owned()),
    ];
    let scene = Scene::merged("first-setup", &base, |repo| {
        repo.write_all(&[
            (CONFIG_PATH, &taskrock_config()),
            (WORKFLOW, "name: check\n"),
        ]);
    });
    let output = harness.verify(&scene, "taskrock");
    assert!(output.status.success(), "{}", cli_verified::text(&output));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "no formula changed\n"
    );
    assert_eq!(
        harness.outputs(),
        "tap=tailrocks/tap\ntap_dir=tailrocks/homebrew-tap\n"
    );
    assert_eq!(harness.server.requests(), Vec::<String>::new());
    assert!(!harness.git_log().contains("HEAD^1:.velnor"));
    assert!(!harness.taps().exists());
    assert!(!harness.record().exists());
}

#[test]
fn cli_help_lists_the_new_commands_and_flags() {
    let help = |args: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_velnor-ci"))
            .args(args)
            .env_clear()
            .output()
            .unwrap_or_else(|e| unreachable!("{e}"));
        assert!(output.status.success(), "{args:?}");
        String::from_utf8_lossy(&output.stdout).into_owned()
    };
    let verify = help(&["homebrew", "verify", "--help"]);
    for flag in ["--gated", "--stage-taps-under", "--detect-record"] {
        assert!(verify.contains(flag), "{flag}");
    }
    assert!(!verify.contains("deferred"));
    assert!(verify.contains("preview"));
    let homebrew = help(&["homebrew", "--help"]);
    for command in ["update", "verify", "check-detected-versions"] {
        assert!(homebrew.contains(command), "{command}");
    }
}

#[test]
fn cli_removed_flags_are_refused_by_clap() {
    for flag in ["--config", "--formulas-dir", "--base"] {
        let output = Command::new(env!("CARGO_BIN_EXE_velnor-ci"))
            .args(["homebrew", "verify", "--gated=", flag, "x"])
            .env_clear()
            .output()
            .unwrap_or_else(|e| unreachable!("{e}"));
        assert_eq!(output.status.code(), Some(2), "{flag}");
    }
}
