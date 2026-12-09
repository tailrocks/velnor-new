// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::os::unix::fs::PermissionsExt;

use velnor_runner_host::{HostError, RustRunnerFailure};

use super::support::{Fixture, GUEST, SECRET_JIT, facts, jit, reservation, runner_lines};

const RUNNER: &str = "/var/lib/velnor/bin/velnor-runner";
const INSTALLED: &str = "var/lib/velnor/bin/velnor-runner";

#[tokio::test(flavor = "current_thread")]
async fn a_production_launcher_starts_the_job_sandbox_and_never_the_runner_directly()
-> Result<(), Box<dyn Error>> {
    let fixture = Fixture::ready()?;
    let launcher = fixture.launcher();
    let user = launcher.ensure_machine()?;
    let before = fixture.log()?.len();
    let secrets = [(71, "first-secret-jit"), (72, SECRET_JIT)];
    for (number, secret) in secrets {
        let mut job = launcher.start_job(reservation(number)?, &jit(secret), &facts(), &user)?;
        assert!(job.wait().await?.success());
    }

    let log = fixture.log()?;
    let calls: Vec<&str> = log[before..]
        .iter()
        .filter_map(|line| line.strip_prefix(&format!("{GUEST} {RUNNER} ")))
        .collect();
    assert_eq!(calls.len(), 2, "{log:?}");
    for (call, (number, secret)) in calls.iter().zip(secrets) {
        let (own, command) = call
            .split_once(" -- ")
            .ok_or("the sandbox has no command after --")?;
        assert!(
            own.starts_with(&format!("sandbox --profile job --reservation {number} ")),
            "{call}"
        );
        assert!(own.split(' ').all(|word| word != "run"), "{call}");
        assert_eq!(command, format!("{RUNNER} run --jit - --work-dir /work"));
        assert!(own.ends_with(" --stdin-frames"), "{call}");
        assert!(!call.contains(secret), "the JIT reached argv: {call}");
        assert_eq!(
            std::fs::read_to_string(fixture.seen(&format!("{number}.jit")))?,
            secret
        );
        assert_eq!(
            std::fs::read(fixture.seen(&format!("{number}.json")))?,
            std::fs::read(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../velnor-runner/tests/fixtures/trusted/pull_request.json"
            ))?
        );
    }
    assert_eq!(std::fs::read_dir(&fixture.store)?.count(), 0);
    Ok(())
}

#[tokio::test(flavor = "current_thread")]
async fn a_runner_binary_open_to_group_is_refused_before_the_machine_is_touched()
-> Result<(), Box<dyn Error>> {
    let fixture = Fixture::ready()?;
    let launcher = fixture.launcher();
    let user = launcher.ensure_machine()?;
    let binary = fixture.root.join("host-runner");
    std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o775))?;
    let before = fixture.log()?;
    assert_eq!(
        launcher
            .start_job(reservation(81)?, &jit(SECRET_JIT), &facts(), &user)
            .err(),
        Some(HostError::RustRunner(RustRunnerFailure::BinaryUnsafe))
    );
    assert_eq!(
        fixture.log()?,
        before,
        "a refused start reached the machine"
    );
    assert!(!fixture.seen("81.jit").exists());

    std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o755))?;
    let mut job = launcher.start_job(reservation(82)?, &jit(SECRET_JIT), &facts(), &user)?;
    assert!(job.wait().await?.success());
    Ok(())
}

#[tokio::test(flavor = "current_thread")]
async fn a_guest_runner_replaced_after_the_machine_check_is_refused_at_launch()
-> Result<(), Box<dyn Error>> {
    let fixture = Fixture::ready()?;
    let launcher = fixture.launcher();
    let user = launcher.ensure_machine()?;
    let mut job = launcher.start_job(reservation(91)?, &jit(SECRET_JIT), &facts(), &user)?;
    assert!(job.wait().await?.success());
    assert!(fixture.seen("91.jit").exists());

    std::fs::write(fixture.guest(INSTALLED), "#!/bin/sh\nexit 0\n")?;
    let before = fixture.log()?.len();
    assert_eq!(
        launcher
            .start_job(reservation(92)?, &jit(SECRET_JIT), &facts(), &user)
            .err(),
        Some(HostError::RustRunner(RustRunnerFailure::BinaryCopy))
    );
    let log = fixture.log()?;
    assert!(
        runner_lines(&log[before..]).is_empty(),
        "a sandbox was spawned over a replaced guest runner: {log:?}"
    );
    assert!(!fixture.seen("92.jit").exists());
    Ok(())
}
