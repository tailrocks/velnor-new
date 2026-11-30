// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;

use super::super::net::absent;
use super::super::net::quarantine::Quarantine;
use super::super::net::tool::NetError;

fn directory(name: &str) -> PathBuf {
    let path =
        std::env::temp_dir().join(format!("velnor-quarantine-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    assert!(std::fs::create_dir_all(&path).is_ok());
    path
}

fn stuck() -> anyhow::Error {
    NetError::ToolStuck {
        command: "/usr/sbin/ip link del vj0".to_owned(),
        seconds: 30.0,
        grace: 5.0,
        stderr: String::new(),
    }
    .into()
}

fn killed_in_time() -> anyhow::Error {
    NetError::ToolTimeout {
        command: "/usr/sbin/conntrack -D".to_owned(),
        seconds: 30.0,
        stderr: "0 flow entries".to_owned(),
    }
    .into()
}

#[test]
fn a_slot_whose_tool_did_not_exit_after_its_kill_is_never_handed_to_the_next_job() {
    let quarantine = Quarantine::at(directory("stuck"), "boot-a");
    assert_eq!(quarantine.first_free(|_| false), Some(0));
    let kept = quarantine.on_stuck::<()>(0, Err(stuck()));
    assert!(
        kept.is_err_and(|error| error.to_string().contains("did not exit")),
        "the stuck error was not returned to the caller"
    );
    assert!(quarantine.holds(0));
    assert_eq!(quarantine.first_free(|_| false), Some(1));
    assert_eq!(quarantine.first_free(|slot| slot == 1), Some(2));
}

#[test]
fn a_tool_that_exited_or_was_killed_in_time_quarantines_nothing() {
    let quarantine = Quarantine::at(directory("exited"), "boot-a");
    assert!(quarantine.on_stuck(0, Ok(())).is_ok());
    assert!(quarantine.on_stuck::<()>(1, Err(killed_in_time())).is_err());
    assert!(
        quarantine
            .on_stuck::<()>(2, Err(anyhow::anyhow!("ip failed")))
            .is_err()
    );
    assert!((0..3).all(|slot| !quarantine.holds(slot)));
    assert_eq!(quarantine.first_free(|_| false), Some(0));
}

#[test]
fn a_quarantine_of_an_earlier_boot_frees_its_slot_because_the_stuck_tool_is_gone() {
    let path = directory("boot");
    let earlier = Quarantine::at(path.clone(), "boot-a");
    assert!(earlier.on_stuck::<()>(0, Err(stuck())).is_err());
    let later = Quarantine::at(path, "boot-b");
    assert!(!later.holds(0));
    assert_eq!(later.first_free(|_| false), Some(0));
    assert!(earlier.holds(0));
}

#[test]
fn a_quarantine_that_cannot_be_recorded_is_reported_with_the_stuck_tool() {
    let quarantine = Quarantine::at(directory("missing").join("absent"), "boot-a");
    let error = quarantine.on_stuck::<()>(4, Err(stuck())).err();
    assert!(
        error.as_ref().is_some_and(|error| matches!(
            error.downcast_ref::<NetError>(),
            Some(NetError::ToolStuck { .. })
        )),
        "the stuck tool is not in the error: {error:?}"
    );
    assert!(
        error.is_some_and(|error| format!("{error:#}").contains("quarantine network slot 4")),
        "the record that failed is not named"
    );
}

#[test]
fn only_an_untyped_failure_can_be_read_as_an_absence() {
    let phrase = ["0 flow entries"];
    assert!(absent(
        &anyhow::anyhow!("conntrack failed: 0 flow entries"),
        &phrase
    ));
    assert!(!absent(&killed_in_time(), &phrase));
    assert!(!absent(&stuck(), &["did not exit"]));
    assert!(!absent(
        &anyhow::anyhow!("conntrack failed: forced failure"),
        &phrase
    ));
}
