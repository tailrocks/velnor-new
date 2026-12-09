// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::cli_verified::text;
use super::fixture::{CONFIG_PATH, Harness, Scene, base_files, gitlink, older, symlink};
use crate::homebrew_update::world::World;

#[test]
fn cli_refuses_a_head_config_symlink() {
    let world = World::taskrock();
    let harness = Harness::new("head-symlink-config", &[&world]);
    let scene = Scene::merged("head-symlink-config", &base_files(Some(&older())), |repo| {
        symlink(repo, "README.md", CONFIG_PATH);
    });
    let output = harness.verify(&scene, "taskrock");
    assert_eq!(output.status.code(), Some(1), "{}", text(&output));
    assert!(
        text(&output).contains(&format!(
            "{CONFIG_PATH} has unsupported Git mode 120000 in the pull request\n"
        )),
        "{}",
        text(&output)
    );
    harness.nothing_written();
}

#[test]
fn cli_refuses_a_head_config_gitlink() {
    let world = World::taskrock();
    let harness = Harness::new("head-gitlink-config", &[&world]);
    let scene = Scene::merged("head-gitlink-config", &base_files(Some(&older())), |repo| {
        repo.git(&["rm", "--quiet", "--force", CONFIG_PATH]);
        gitlink(repo, CONFIG_PATH);
    });
    let output = harness.verify(&scene, "taskrock");
    assert_eq!(output.status.code(), Some(1), "{}", text(&output));
    assert!(
        text(&output).contains(&format!(
            "{CONFIG_PATH} has unsupported Git mode 160000 in the pull request\n"
        )),
        "{}",
        text(&output)
    );
    harness.nothing_written();
}
