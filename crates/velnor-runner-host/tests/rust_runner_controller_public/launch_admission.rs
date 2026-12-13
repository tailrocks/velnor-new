// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::checks::{assert_clean, runner_name};
use crate::child;
use crate::child_root;
use crate::events::{Event, wait_for};
use crate::fixtures::{TestResult, WORKFLOW, push_offer};
use crate::harness::World;

#[derive(Clone, Copy)]
enum Fault {
    None,
    MachineProbeFails,
    DrainRequested,
}

fn cleaned(world: &World) -> bool {
    world
        .child_stderr()
        .lines()
        .any(|line| line.starts_with("rust_runner_job=cleaned reservation=1 "))
}

fn inject(world: &World, fault: Fault) -> TestResult<()> {
    match fault {
        Fault::None => {}
        Fault::MachineProbeFails => {
            let missing = world.root.join("no-such-list.json");
            world.configure_orb(&format!("FAKE_ORB_LIST={}\n", missing.display()))?;
            wait_for("the failed machine probe", 40, || {
                world
                    .child_stderr()
                    .contains("rust-runner machine check held")
            });
        }
        Fault::DrainRequested => std::fs::write(world.state.join("drain"), "")?,
    }
    Ok(())
}

fn scenario(test: &str, tag: &'static str, fault: Fault, launches: bool) -> TestResult<()> {
    if let Some(root) = child_root() {
        return child::run(&root);
    }
    let mut world = World::new(tag, 1, true)?;
    std::fs::write(world.seen.join("hold-acquire"), "")?;
    world.queue_message(71, &[push_offer(1, 7101, "main", WORKFLOW)])?;
    world.spawn_controller(test, &[])?;
    world.wait_for_event("the held acquire", 40, |events| {
        events.iter().any(|event| event.label == "acquire")
    });
    inject(&world, fault)?;
    std::fs::write(world.seen.join("release-acquire"), "")?;
    wait_for("the end of the reservation", 60, || {
        world
            .child_stderr()
            .lines()
            .any(|line| line.starts_with("rust_runner_job=ended reservation=1 "))
    });
    world.configure_orb("")?;
    wait_for("the cleanup of the reservation", 60, || cleaned(&world));

    let events = world.events();
    let started = events.iter().any(Event::is_runner_start);
    let stderr = world.child_stderr();
    let reached_guest = world.seen.join("1.jit").exists();
    world.stop()?;
    assert_eq!(world.finish()?, "Ok(Shutdown)");
    assert_eq!(started, launches, "{stderr}");
    assert_eq!(reached_guest, launches, "{stderr}");
    assert_eq!(
        stderr.contains("rust_runner_job=started reservation=1"),
        launches,
        "{stderr}"
    );
    if !launches {
        assert!(
            events.iter().any(|event| event.label == "jit"),
            "the acquire never created its runner, so the window was not exercised"
        );
        assert!(events.iter().any(|event| event.label == "runner.delete"
            && event.field("name") == runner_name(1)
            && event.field("status") == "204"));
    }
    assert_clean(&world, "1");
    Ok(())
}

#[test]
fn an_acquire_in_flight_launches_when_nothing_changed() -> TestResult<()> {
    scenario(
        "admission::launch_admission::an_acquire_in_flight_launches_when_nothing_changed",
        "T70",
        Fault::None,
        true,
    )
}

#[test]
fn an_acquire_in_flight_does_not_launch_after_the_machine_probe_failed() -> TestResult<()> {
    scenario(
        "admission::launch_admission::an_acquire_in_flight_does_not_launch_after_the_machine_probe_failed",
        "T71",
        Fault::MachineProbeFails,
        false,
    )
}

#[test]
fn an_acquire_in_flight_does_not_launch_after_a_drain_was_requested() -> TestResult<()> {
    scenario(
        "admission::launch_admission::an_acquire_in_flight_does_not_launch_after_a_drain_was_requested",
        "T72",
        Fault::DrainRequested,
        false,
    )
}
