// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::path::Path;
use std::time::Duration;

use velnor_runner_host::{HostError, ReservationId, RustRunnerFailure, RustRunnerLauncher};

use super::support::Fixture;

const CHILD: &str = "VELNOR_TEST_STORE_CHILD";

type Check = Result<(), Box<dyn Error>>;

fn prepared() -> Result<Fixture, Box<dyn Error>> {
    let fixture = Fixture::ready()?;
    fixture.launcher().ensure_machine()?;
    Ok(fixture)
}

pub(super) fn orb_output_over_the_capture_bound() -> Check {
    let fixture = prepared()?;
    fixture.configure("FAKE_ORB_PS_ENDLESS=1\n")?;
    assert_eq!(
        fixture
            .launcher()
            .with_orb_deadline(Duration::from_secs(20))
            .list_processes()
            .err(),
        Some(HostError::RustRunner(RustRunnerFailure::OrbOutputTooLarge)),
        "an orb call may not fill host memory with its output"
    );
    Ok(())
}

pub(super) fn one_controller_per_host_store() -> Check {
    let fixture = prepared()?;
    let first = fixture.launcher().hold_host()?;
    assert_eq!(
        fixture.launcher().hold_host().err(),
        Some(HostError::RustRunner(RustRunnerFailure::HostStoreHeld)),
        "a second holder of the same host store"
    );
    drop(first);
    fixture.launcher().hold_host()?;
    Ok(())
}

pub(super) fn ignores_a_store_override_in_the_environment(test: &str) -> Check {
    if std::env::var_os(CHILD).is_some() {
        println!(
            "STORE={}",
            RustRunnerLauncher::from_environment()
                .host_store()
                .display()
        );
        return Ok(());
    }
    let output = std::process::Command::new(std::env::current_exe()?)
        .args(["--exact", test, "--nocapture"])
        .env(CHILD, "1")
        .env("VELNOR_HOST_STORE", "/var/tmp/an-override")
        .output()?;
    let reported = String::from_utf8(output.stdout)?;
    assert!(output.status.success(), "{reported}");
    let production = Path::new("/").join("Users/Shared/velnor");
    assert!(
        reported
            .lines()
            .any(|line| line == format!("STORE={}", production.display())),
        "the production store followed an environment override: {reported}"
    );
    Ok(())
}

const RUNNER_ENTRY: &str = "7001 /var/lib/velnor/bin/velnor-runner run\n";
const GUEST_COMPLETE_ADAPTER: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/orb_guest_complete.ts"
);

fn raw_stdout_fixture() -> Result<Fixture, Box<dyn Error>> {
    let fixture = Fixture::ready()?;
    std::fs::copy(GUEST_COMPLETE_ADAPTER, fixture.root.join("orb"))?;
    Ok(fixture)
}

fn process_list_with_tail(tail: &str) -> String {
    format!("1 /sbin/init\n{RUNNER_ENTRY}{tail}")
}

#[test]
fn rust_runner_list_processes_accepts_a_single_canonical_sentinel() -> Check {
    let fixture = raw_stdout_fixture()?;
    std::fs::write(
        fixture.root.join("orb.stdout"),
        process_list_with_tail("\nvelnor-orb-end 0\n"),
    )?;
    let processes = fixture.launcher().list_processes()?;
    let pids: Vec<u32> = processes.iter().map(|process| process.pid).collect();
    assert_eq!(pids, [1, 7001]);
    Ok(())
}

#[test]
fn rust_runner_list_processes_rejects_incomplete_sentinel_output() -> Check {
    let fixture = raw_stdout_fixture()?;
    for status in [
        "256", "-1", "+1", " 1", "1 ", "", "0x", "0x1", "007", "00", "1\r", "a", "0junk",
    ] {
        std::fs::write(
            fixture.root.join("orb.stdout"),
            process_list_with_tail(&format!("\nvelnor-orb-end {status}\n")),
        )?;
        assert_eq!(
            fixture.launcher().list_processes().err(),
            Some(HostError::RustRunner(
                RustRunnerFailure::OrbOutputIncomplete
            )),
            "malformed status {status:?}"
        );
    }

    let mut cases = vec![
        ("empty output", String::new()),
        ("missing sentinel", process_list_with_tail("")),
        (
            "sentinel without its leading newline",
            "velnor-orb-end 0\n".to_owned(),
        ),
        (
            "sentinel without its final newline",
            process_list_with_tail("\nvelnor-orb-end 0"),
        ),
        (
            "bytes after the final tail",
            process_list_with_tail("\nvelnor-orb-end 0\nmore"),
        ),
        (
            "a blank line after the final tail",
            process_list_with_tail("\nvelnor-orb-end 0\n\n"),
        ),
        (
            "a sentinel repeated in the middle",
            process_list_with_tail("\nvelnor-orb-end 0\n7002 sleep 600\n\nvelnor-orb-end 0\n"),
        ),
        (
            "a leading sentinel",
            format!(
                "velnor-orb-end 0\n{}",
                process_list_with_tail("\nvelnor-orb-end 0\n")
            ),
        ),
    ];
    let tail = "\nvelnor-orb-end 25\n";
    for cut in 0..tail.len() {
        cases.push((
            "a proper prefix of the tail",
            process_list_with_tail(&tail[..cut]),
        ));
    }
    for (name, output) in cases {
        std::fs::write(fixture.root.join("orb.stdout"), output)?;
        assert_eq!(
            fixture.launcher().list_processes().err(),
            Some(HostError::RustRunner(
                RustRunnerFailure::OrbOutputIncomplete
            )),
            "{name}"
        );
    }
    Ok(())
}

#[test]
fn rust_runner_orb_output_incomplete_hides_no_process() -> Check {
    let pids = |fixture: &Fixture| -> Result<Vec<u32>, HostError> {
        Ok(fixture
            .launcher()
            .list_processes()?
            .iter()
            .map(|process| process.pid)
            .collect())
    };
    let listed = prepared()?;
    std::fs::write(listed.root.join("ps.table"), RUNNER_ENTRY)?;
    assert_eq!(pids(&listed), Ok(vec![1, 7001]));
    let cut = prepared()?;
    std::fs::write(cut.root.join("ps.table"), RUNNER_ENTRY)?;
    cut.configure("FAKE_ORB_PS_TRUNCATE=1\n")?;
    assert_eq!(
        pids(&cut),
        Err(HostError::RustRunner(
            RustRunnerFailure::OrbOutputIncomplete
        )),
        "a listing cut after PID 1 must not pass for a listing without the runner"
    );
    Ok(())
}

#[test]
fn rust_runner_orb_output_incomplete_hides_no_survivor() -> Check {
    let survivors = "FAKE_GUEST_MOUNTS=/srv/velnor/gen/work/12/tools btrfs;/srv/velnor/gen/work/13/tools btrfs\n";
    let plant = |fixture: &Fixture| -> Check {
        for reservation in [12, 13] {
            let file = fixture.guest(&format!("srv/velnor/gen/work/{reservation}/tools/data"));
            std::fs::create_dir_all(file.parent().ok_or("no parent")?)?;
            std::fs::write(file, "x")?;
        }
        std::fs::write(fixture.root.join("ps.table"), "")?;
        Ok(())
    };
    let listed = prepared()?;
    plant(&listed)?;
    listed.configure(survivors)?;
    let left: Vec<u64> = listed
        .launcher()
        .sweep()?
        .into_iter()
        .map(ReservationId::get)
        .collect();
    assert_eq!(left, [12, 13]);
    let cut = prepared()?;
    plant(&cut)?;
    cut.configure(&format!(
        "{survivors}FAKE_ORB_CUT=/var/lib/velnor/bin/velnor-runner\n"
    ))?;
    assert_eq!(
        cut.launcher().sweep().err(),
        Some(HostError::RustRunner(
            RustRunnerFailure::OrbOutputIncomplete
        )),
        "a survivor listing cut after its first line must not read as a shorter listing"
    );
    Ok(())
}
