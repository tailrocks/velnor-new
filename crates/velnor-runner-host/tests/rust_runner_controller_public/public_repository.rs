// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::events::wait_for;
use super::fixtures::{TestResult, host_toml, public_repository_pull_request_host_toml};
use super::harness::World;
use super::source::admits_same_repository_pull_requests_and_refuses_forks;

const VISIBILITY_HELD: &str = "rust-runner startup held: the repository visibility differs from the one saved at connect; run velnor-host connect again to refresh it";

fn holds_on_a_changed_visibility(
    test: &str,
    tag: &'static str,
    host_toml: &str,
    served_private: &str,
) -> TestResult<()> {
    let mut world = World::new(tag, 1, true)?;
    world.write_host_toml_text(host_toml)?;
    world.spawn_controller(test, &[("FAKE_GITHUB_PRIVATE", served_private)])?;
    wait_for("the held startup that names the visibility", 60, || {
        world.child_stderr().contains(VISIBILITY_HELD)
    });
    world.stop()?;
    assert_eq!(world.finish()?, "Ok(Shutdown)");
    let stderr = world.child_stderr();
    assert!(
        !stderr.contains("registration rejected"),
        "the hold was reported as a rejected registration: {stderr}"
    );
    assert!(world.gh("scaleset.get").is_empty());
    assert!(world.gh("session.create").is_empty());
    Ok(())
}

#[test]
fn rust_runner_controller_on_a_public_repository_admits_same_repository_pull_requests_and_launches_nothing_for_forks()
-> TestResult<()> {
    if let Some(root) = super::child_root() {
        return super::child::run(&root);
    }
    admits_same_repository_pull_requests_and_refuses_forks(
        "public_repository::rust_runner_controller_on_a_public_repository_admits_same_repository_pull_requests_and_launches_nothing_for_forks",
        &public_repository_pull_request_host_toml()?,
        &[("FAKE_GITHUB_PRIVATE", "false")],
    )
}

#[test]
fn rust_runner_controller_holds_a_private_connection_whose_repository_turned_public()
-> TestResult<()> {
    if let Some(root) = super::child_root() {
        return super::child::run(&root);
    }
    holds_on_a_changed_visibility(
        "public_repository::rust_runner_controller_holds_a_private_connection_whose_repository_turned_public",
        "T40b",
        &host_toml(1)?,
        "false",
    )
}

#[test]
fn rust_runner_controller_holds_a_public_connection_whose_repository_turned_private()
-> TestResult<()> {
    if let Some(root) = super::child_root() {
        return super::child::run(&root);
    }
    holds_on_a_changed_visibility(
        "public_repository::rust_runner_controller_holds_a_public_connection_whose_repository_turned_private",
        "T40c",
        &public_repository_pull_request_host_toml()?,
        "true",
    )
}
