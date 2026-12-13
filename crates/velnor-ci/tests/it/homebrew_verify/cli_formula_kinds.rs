// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;

use super::cli_verified::text;
use super::fixture::{FORMULA, Harness, Scene, base_files, newer, older, symlink};
use crate::homebrew_update::world::World;

#[test]
fn cli_a_changed_formula_committed_as_executable_is_verified() {
    let world = World::taskrock();
    let harness = Harness::new("executable-formula", &[&world]);
    let scene = Scene::merged("executable-formula", &base_files(Some(&older())), |repo| {
        repo.write(FORMULA, &newer());
        repo.make_executable(FORMULA);
    });
    let output = harness.verify(&scene, "taskrock");
    assert!(output.status.success(), "{}", text(&output));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "taskrock: verified 0.4.1\n"
    );
}

#[test]
fn cli_a_formula_proposal_committed_as_executable_is_verified() {
    let world = World::taskrock();
    let mut harness = Harness::new("executable-proposal", &[&world]);
    let scene = Scene::merged("executable-proposal", &base_files(Some(&older())), |repo| {
        repo.write(FORMULA, &newer());
        repo.make_executable(FORMULA);
    });
    harness.write_event(&scene, "velnor/formula/taskrock", "tailrocks/homebrew-tap");
    let output = harness.verify(&scene, "taskrock");
    assert!(output.status.success(), "{}", text(&output));
}

#[test]
fn cli_a_symlinked_base_formula_is_refused_even_when_its_target_is_valid() {
    let world = World::taskrock();
    let harness = Harness::new("symlinked-base-formula", &[&world]);
    let scene = Scene::merged_over(
        "symlinked-base-formula",
        &base_files(Some(&older())),
        |repo| {
            repo.write("Formula/prior.rb", &older());
            symlink(repo, "Formula/prior.rb", FORMULA);
        },
        |repo| {
            fs::remove_file(repo.root().join(FORMULA)).unwrap_or_else(|e| unreachable!("{e}"));
            repo.write(FORMULA, &newer());
        },
    );
    let output = harness.verify(&scene, "taskrock");
    assert_eq!(output.status.code(), Some(1), "{}", text(&output));
    assert!(text(&output).contains(FORMULA), "{}", text(&output));
    harness.nothing_written();
}

#[test]
fn cli_a_gitlink_base_formula_is_refused() {
    let world = World::taskrock();
    let harness = Harness::new("gitlink-base-formula", &[&world]);
    let scene = Scene::merged_with_base_gitlink(
        "gitlink-base-formula",
        &base_files(Some(&older())),
        FORMULA,
        |repo| repo.write(FORMULA, &newer()),
    );
    let output = harness.verify(&scene, "taskrock");
    assert_eq!(output.status.code(), Some(1), "{}", text(&output));
    assert_eq!(
        text(&output),
        "velnor-ci: Formula/taskrock.rb is not a regular file\n"
    );
    harness.nothing_written();
}
