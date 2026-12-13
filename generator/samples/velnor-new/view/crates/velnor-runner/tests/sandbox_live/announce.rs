// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::support::{Sandbox, cleanup, install_runner, started_record, text};

const JOB: &str = include_str!("../../fixtures/exec/hello.json");
const JOB_PATH: &str = "/var/lib/velnor/bin/velnor-announce-job.json";

#[test]
fn the_real_runner_announces_the_start_of_a_job_as_the_user_of_the_job() {
    let installed = install_runner("velnor-runner-announce");
    assert!(std::fs::write(JOB_PATH, JOB).is_ok());
    let sandbox = Sandbox::new("announce");
    let output = sandbox.run(&[&installed, "exec", "--job", JOB_PATH]);
    let _ = std::fs::remove_file(&installed);
    let _ = std::fs::remove_file(JOB_PATH);
    assert!(output.status.success(), "{}", text(&output));
    assert_eq!(started_record(&sandbox), "{\"started\":true}");
    assert!(cleanup(&sandbox).status.success());
}
