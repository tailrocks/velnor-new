// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, Instant};

use super::support::{FIRST_PROVISION_CALL, Fixture, INSTALLED_STAT_CALL};

type Check = Result<(), Box<dyn Error>>;

const INSTALLED: &str = "var/lib/velnor/bin/velnor-runner";
const STAGE: &str = "var/lib/velnor/bin/.stage";
const SLOW: &str = "FAKE_ORB_SLOW_GUEST_MS=300\n";

fn replace_host(fixture: &Fixture, text: &str) -> Check {
    let next = fixture.root.join("host-runner.next");
    std::fs::write(&next, text)?;
    std::fs::set_permissions(&next, std::fs::Permissions::from_mode(0o755))?;
    std::fs::rename(next, fixture.root.join("host-runner"))?;
    Ok(())
}

fn installed(fixture: &Fixture) -> Result<String, Box<dyn Error>> {
    Ok(std::fs::read_to_string(fixture.guest(INSTALLED))?)
}

fn provisioned(text: &str) -> Result<Fixture, Box<dyn Error>> {
    let fixture = Fixture::ready()?;
    replace_host(&fixture, text)?;
    fixture.launcher().ensure_machine()?;
    Ok(fixture)
}

fn stage_writes(fixture: &Fixture) -> Result<usize, Box<dyn Error>> {
    Ok(fixture
        .log()?
        .iter()
        .filter(|line| line.contains("umask 077"))
        .count())
}

#[test]
fn two_concurrent_refreshes_both_succeed_and_install_the_host_runner() -> Check {
    let fixture = provisioned("installed-build")?;
    replace_host(&fixture, "replaced-on-the-host")?;
    fixture.configure(SLOW)?;
    let launcher = fixture.launcher();
    let other = launcher.clone();
    let (first, second) = std::thread::scope(|scope| {
        let first = scope.spawn(|| launcher.refresh_guest_runner());
        let second = scope.spawn(|| other.refresh_guest_runner());
        (first.join(), second.join())
    });
    assert_eq!(first.map_err(|_| "panic")?, Ok(()));
    assert_eq!(second.map_err(|_| "panic")?, Ok(()));
    assert_eq!(installed(&fixture)?, "replaced-on-the-host");
    assert!(!fixture.guest(STAGE).exists());
    Ok(())
}

#[test]
fn a_host_runner_replaced_mid_refresh_installs_the_bytes_it_hashed() -> Check {
    let fixture = provisioned("installed-build")?;
    replace_host(&fixture, "first-replacement")?;
    let hold = fixture.hold_guest_call(INSTALLED_STAT_CALL)?;
    let launcher = fixture.launcher();
    let refreshed = std::thread::scope(|scope| {
        let running = scope.spawn(|| launcher.refresh_guest_runner());
        fixture.wait_held().expect("the held installed-runner stat");
        replace_host(&fixture, "second-replacement").expect("the replacement");
        std::fs::remove_file(&hold).expect("the release");
        running.join()
    });
    assert_eq!(refreshed.map_err(|_| "panic")?, Ok(()));
    assert_eq!(installed(&fixture)?, "first-replacement");
    fixture.configure("")?;
    launcher.refresh_guest_runner()?;
    assert_eq!(installed(&fixture)?, "second-replacement");
    Ok(())
}

#[test]
fn provisioning_and_a_refresh_at_launch_do_not_collide_on_the_stage() -> Check {
    let fixture = provisioned("installed-build")?;
    replace_host(&fixture, "replaced-on-the-host")?;
    fixture.configure("FAKE_ORB_SLOW_GUEST_MS=200\n")?;
    let before = stage_writes(&fixture)?;
    let provisioning = fixture.launcher();
    let launching = fixture.launcher();
    let (ensured, refreshed) = std::thread::scope(|scope| {
        let ensure = scope.spawn(|| provisioning.ensure_machine().map(|_| ()));
        let deadline = Instant::now() + Duration::from_secs(60);
        while stage_writes(&fixture).expect("the log") == before && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        let refresh = scope.spawn(|| launching.refresh_guest_runner());
        (ensure.join(), refresh.join())
    });
    assert_eq!(ensured.map_err(|_| "panic")?, Ok(()));
    assert_eq!(refreshed.map_err(|_| "panic")?, Ok(()));
    assert_eq!(installed(&fixture)?, "replaced-on-the-host");
    assert!(!fixture.guest(STAGE).exists());
    Ok(())
}

#[test]
fn a_machine_probe_that_was_held_before_its_refresh_never_rolls_the_runner_back() -> Check {
    let fixture = provisioned("installed-build")?;
    replace_host(&fixture, "probe-build")?;
    let hold = fixture.hold_guest_call(FIRST_PROVISION_CALL)?;
    let probe = fixture.launcher();
    let launch = fixture.launcher();
    let (probed, launched) = std::thread::scope(|scope| {
        let probing = scope.spawn(|| probe.ensure_machine().map(|_| ()));
        fixture.wait_held().expect("the held probe");
        replace_host(&fixture, "newer-build").expect("the replacement");
        let launched = launch.refresh_guest_runner();
        std::fs::remove_file(&hold).expect("the release");
        (probing.join(), launched)
    });
    assert_eq!(launched, Ok(()));
    assert_eq!(probed.map_err(|_| "panic")?.map(drop), Ok(()));
    assert_eq!(installed(&fixture)?, "newer-build");
    Ok(())
}
