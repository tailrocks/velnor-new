// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::os::unix::fs::PermissionsExt;

use crate::checks::assert_clean;
use crate::child::{self, MACHINE_PROBE_MS};
use crate::child_root;
use crate::events::{Event, wait_for};
use crate::fixtures::{TestResult, WORKFLOW, push_offer};
use crate::harness::World;

const INSTALLED: &str = "guest/var/lib/velnor/bin/velnor-runner";
const REPLACEMENT: &str = "a different runner build";

const NO_PROBE_MS: &str = "3600000";

fn stage_writes(world: &World) -> Vec<Event> {
    world
        .events()
        .into_iter()
        .filter(|event| event.is_orb("umask 077"))
        .collect()
}

fn replace_host_runner(world: &World) -> TestResult<()> {
    let staging = world.root.join("host-runner.next");
    std::fs::write(&staging, REPLACEMENT)?;
    std::fs::set_permissions(&staging, std::fs::Permissions::from_mode(0o755))?;
    std::fs::rename(staging, world.root.join("host-runner"))?;
    Ok(())
}

#[test]
fn a_host_runner_replaced_after_ready_is_refreshed_and_the_offer_starts_with_the_new_copy()
-> TestResult<()> {
    if let Some(root) = child_root() {
        return child::run(&root);
    }
    let mut world = World::new("T73", 1, true)?;
    world.spawn_controller(
        "launch_refresh::a_host_runner_replaced_after_ready_is_refreshed_and_the_offer_starts_with_the_new_copy",
        &[(MACHINE_PROBE_MS, NO_PROBE_MS)],
    )?;
    wait_for("the ready heartbeat", 60, || {
        world.heartbeat_phase().as_deref() == Some("ready")
    });
    replace_host_runner(&world)?;
    assert_ne!(
        std::fs::read(world.root.join(INSTALLED))?,
        REPLACEMENT.as_bytes()
    );
    assert_eq!(stage_writes(&world).len(), 1);

    world.queue_message(73, &[push_offer(1, 7301, "main", WORKFLOW)])?;
    wait_for("the job to start", 60, || {
        world
            .child_stderr()
            .contains("rust_runner_job=started reservation=1")
            && world.events().iter().any(Event::is_runner_start)
    });
    let stderr = world.child_stderr();
    assert_eq!(
        std::fs::read(world.root.join(INSTALLED))?,
        REPLACEMENT.as_bytes()
    );
    let writes = stage_writes(&world);
    let start = world
        .events()
        .into_iter()
        .find(Event::is_runner_start)
        .ok_or("the runner start")?;
    assert_eq!(writes.len(), 2, "{stderr}");
    assert!(
        writes[1].seq < start.seq,
        "the runner started before the guest copy was refreshed: {stderr}"
    );
    assert!(world.seen.join("1.jit").exists(), "{stderr}");
    assert!(!stderr.contains("start failed"), "{stderr}");
    assert!(!stderr.contains("refused to launch"), "{stderr}");
    world.stop()?;
    assert_eq!(world.finish()?, "Ok(Shutdown)");
    assert_clean(&world, "1");
    Ok(())
}
