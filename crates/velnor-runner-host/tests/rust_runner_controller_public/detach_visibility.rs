// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::child::SUPERVISED;
use super::fixtures::{KEYCHAIN_REFERENCE, Spec, TestResult, host_toml_of};
use super::harness::World;
use super::world_files::TOKEN_A;

pub(super) fn run(test: &str) -> TestResult<()> {
    let lab = Spec::lab(KEYCHAIN_REFERENCE);
    let mut world = World::new("V1", 1, false)?;
    let single = host_toml_of(1, &[lab])?;
    let none = host_toml_of(1, &[])?;
    world.write_host_toml_text(&single)?;
    world.spawn_controller(test, &[(SUPERVISED, "1")])?;
    world.wait_census("the connection serving", &single, &["lab"]);
    world.stop()?;
    assert_eq!(world.finish()?, "Ok(Stopped)");

    world.write_marker("connection-drain/lab", TOKEN_A)?;
    world.write_host_toml_text(&none)?;
    world.publish_empty_census(&none, "reconciled")?;

    let other = host_toml_of(
        1,
        &[Spec {
            repository_id: 99,
            ..lab
        }],
    )?;
    let refused = world.detach_with(
        test,
        "lab",
        &other,
        30_000,
        &[("FAKE_GITHUB_PRIVATE", "false")],
    )?;
    assert!(
        !refused.starts_with("Ok(Deleted"),
        "a binding of another repository id was accepted: {refused}"
    );
    assert!(world.gh("scaleset.delete").is_empty());

    let outcome = world.detach_with(
        test,
        "lab",
        &single,
        30_000,
        &[("FAKE_GITHUB_PRIVATE", "false")],
    )?;
    assert_eq!(outcome, "Ok(Deleted)");
    assert_eq!(world.gh("scaleset.delete").len(), 1);
    assert!(world.fake_state()?["scale_sets"]["velnor-lab"].is_null());
    Ok(())
}
