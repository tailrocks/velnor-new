// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::cli_verified::text;
use super::fixture::{CONFIG_PATH, FORMULA, Harness, Scene, base_files, newer, older, symlink};
use crate::homebrew_update::world::World;

#[test]
fn cli_refuses_malformed_event_shas_before_running_git() {
    let world = World::taskrock();
    let mut harness = Harness::new("malformed-event-head-sha", &[&world]);
    let scene = Scene::single_parent("malformed-event-head-sha", &base_files(Some(&older())));
    let valid_sha = scene.commit("HEAD");
    harness.write_event_text(&format!(
        "{{\"pull_request\":{{\"base\":{{\"sha\":\"{valid_sha}\"}},\"head\":{{\"sha\":\"--upload-pack=x\",\"ref\":\"feature\",\"repo\":{{\"full_name\":\"tailrocks/homebrew-tap\"}}}}}}}}"
    ));
    let output = harness.verify(&scene, "taskrock");
    assert_eq!(output.status.code(), Some(1), "{}", text(&output));
    assert!(
        text(&output).contains("malformed head.sha"),
        "{}",
        text(&output)
    );
    assert_eq!(harness.git_log(), "");
    harness.nothing_written();
}

#[test]
fn cli_a_symlinked_config_blob_is_refused() {
    let world = World::taskrock();
    let harness = Harness::new("symlinked-config", &[&world]);
    let scene = Scene::merged_over(
        "symlinked-config",
        &base_files(Some(&older())),
        |repo| symlink(repo, "README.md", CONFIG_PATH),
        |repo| repo.write(FORMULA, &newer()),
    );
    let output = harness.verify(&scene, "taskrock");
    assert_eq!(output.status.code(), Some(1), "{}", text(&output));
    assert!(
        text(&output).contains(&format!("{CONFIG_PATH} has unsupported Git mode 120000")),
        "{}",
        text(&output)
    );
    harness.nothing_written();
}

