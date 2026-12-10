// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use velnor_runner_host::{HostError, RustRunnerFailure};

use super::support::{Fixture, SECRET_JIT, STAGE_CALL, facts, jit, reservation};

type Check = Result<(), Box<dyn Error>>;

const INSTALLED: &str = "var/lib/velnor/bin/velnor-runner";

fn unsafe_binary() -> Result<(), HostError> {
    Err(HostError::RustRunner(RustRunnerFailure::BinaryUnsafe))
}

fn host_runner(fixture: &Fixture, text: &str) -> Check {
    std::fs::write(fixture.root.join("host-runner"), text)?;
    Ok(())
}

fn lister_running_once(fixture: &Fixture, action: &str) -> Result<PathBuf, Box<dyn Error>> {
    let lister = fixture.root.join("lister");
    let marker = fixture.root.join("lister.ran");
    std::fs::write(
        &lister,
        format!(
            "#!/bin/sh\nif [ ! -e '{marker}' ]; then : > '{marker}'; {action}; fi\nexec /bin/ls \"$@\"\n",
            marker = marker.display()
        ),
    )?;
    std::fs::set_permissions(&lister, std::fs::Permissions::from_mode(0o755))?;
    Ok(lister)
}

#[test]
fn a_host_runner_made_writable_after_the_check_is_refused_and_never_installed() -> Check {
    let fixture = Fixture::ready()?;
    host_runner(&fixture, "installed-build")?;
    fixture.launcher().ensure_machine()?;
    host_runner(&fixture, "replaced-on-the-host")?;
    let binary = fixture.root.join("host-runner");
    let lister = lister_running_once(&fixture, &format!("/bin/chmod 0666 '{}'", binary.display()))?;
    let refreshed = fixture
        .launcher()
        .with_lister(lister)
        .refresh_guest_runner();
    assert_eq!(refreshed, unsafe_binary());
    assert_eq!(
        std::fs::read_to_string(fixture.guest(INSTALLED))?,
        "installed-build"
    );
    Ok(())
}

#[test]
fn a_host_runner_swapped_after_the_check_is_refused_and_never_installed() -> Check {
    let fixture = Fixture::ready()?;
    host_runner(&fixture, "installed-build")?;
    fixture.launcher().ensure_machine()?;
    host_runner(&fixture, "vetted-then-swapped")?;
    let binary = fixture.root.join("host-runner");
    let other = fixture.root.join("other-runner");
    std::fs::write(&other, "an unvetted runner")?;
    std::fs::set_permissions(&other, std::fs::Permissions::from_mode(0o755))?;
    let lister = lister_running_once(
        &fixture,
        &format!("/bin/mv -f '{}' '{}'", other.display(), binary.display()),
    )?;
    let refreshed = fixture
        .launcher()
        .with_lister(lister)
        .refresh_guest_runner();
    assert_eq!(refreshed, unsafe_binary());
    assert_eq!(
        std::fs::read_to_string(fixture.guest(INSTALLED))?,
        "installed-build"
    );
    Ok(())
}

#[test]
fn a_host_runner_rewritten_in_place_during_the_refresh_installs_the_bytes_it_hashed() -> Check {
    let fixture = Fixture::ready()?;
    host_runner(&fixture, "installed-build")?;
    fixture.launcher().ensure_machine()?;
    host_runner(&fixture, "first-contents")?;
    let hold = fixture.hold_guest_call(STAGE_CALL)?;
    let launcher = fixture.launcher();
    let refreshed = std::thread::scope(|scope| {
        let running = scope.spawn(|| launcher.refresh_guest_runner());
        fixture.wait_held().expect("the held stage write");
        host_runner(&fixture, "second-contents").expect("the rewrite");
        std::fs::remove_file(&hold).expect("the release");
        running.join()
    });
    assert_eq!(refreshed.map_err(|_| "panic")?, Ok(()));
    assert_eq!(
        std::fs::read_to_string(fixture.guest(INSTALLED))?,
        "first-contents"
    );
    assert_eq!(std::fs::read_dir(&fixture.store)?.count(), 0);
    Ok(())
}

#[tokio::test(flavor = "current_thread")]
async fn a_start_refuses_a_guest_copy_that_is_not_the_verified_host_runner() -> Check {
    let fixture = Fixture::ready()?;
    host_runner(&fixture, "installed-build")?;
    let launcher = fixture.launcher();
    let user = launcher.ensure_machine()?;
    host_runner(&fixture, "replaced-after-provisioning")?;
    let before = fixture.log()?.len();
    let started = launcher.start_job(reservation(91)?, &jit(SECRET_JIT), &facts(), &user);
    assert_eq!(
        started.err(),
        Some(HostError::RustRunner(RustRunnerFailure::BinaryCopy))
    );
    assert!(
        fixture.log()?[before..]
            .iter()
            .all(|line| !line.contains(" sandbox ")),
        "a sandbox started from an unverified copy"
    );
    assert!(!fixture.seen("91.jit").exists());
    Ok(())
}
