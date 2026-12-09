// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::process::{Command, Stdio};

use super::support::{Sandbox, cleanup, install_runner, text, unstarted};

const JOB: &str = include_str!("../../fixtures/exec/descriptors.json");
const JOB_PATH: &str = "/var/lib/velnor/bin/velnor-descriptors-job.json";
const BROKER_JOB_PATH: &str = "/var/lib/velnor/bin/velnor-descriptors-broker-job.json";
const LEAK: &str = "exec 7</etc/hostname 8</etc/hostname; exec \"$@\"";

#[test]
fn a_step_behind_the_real_runner_inherits_no_descriptor_above_2() {
    let installed = install_runner("velnor-runner-descriptors");
    assert!(std::fs::write(JOB_PATH, JOB).is_ok());
    let sandbox = Sandbox::new("descriptors");
    let command = sandbox.command(&[&installed, "exec", "--job", JOB_PATH]);
    let output = unstarted(
        Command::new("/bin/sh")
            .args(["-c", LEAK, "sh"])
            .arg(command.get_program())
            .args(command.get_args())
            .stdin(Stdio::null())
            .output(),
    );
    let _ = std::fs::remove_file(&installed);
    let _ = std::fs::remove_file(JOB_PATH);
    assert!(output.status.success(), "{}", text(&output));
    let listed: Vec<String> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(|line| line.trim().to_owned())
        .filter(|line| line.starts_with("0 "))
        .collect();
    assert_eq!(listed, ["0 1 2 3"], "{}", text(&output));
    assert!(cleanup(&sandbox).status.success());
}

#[test]
fn a_step_behind_the_runner_inherits_neither_the_broker_nor_the_started_descriptor() {
    let installed = install_runner("velnor-runner-broker-descriptors");
    assert!(std::fs::write(BROKER_JOB_PATH, JOB).is_ok());
    let sandbox = Sandbox::new("descriptors-broker").with_jit("jit");
    let output = sandbox.run(&[&installed, "exec", "--job", BROKER_JOB_PATH]);
    let _ = std::fs::remove_file(&installed);
    let _ = std::fs::remove_file(BROKER_JOB_PATH);
    assert!(output.status.success(), "{}", text(&output));
    let listed: Vec<String> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(|line| line.trim().to_owned())
        .filter(|line| line.starts_with("0 "))
        .collect();
    assert_eq!(listed, ["0 1 2 3"], "{}", text(&output));
    assert!(cleanup(&sandbox).status.success());
}
