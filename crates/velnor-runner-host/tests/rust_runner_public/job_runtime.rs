// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_runner_host::{HostConfig, HostError};

use super::config_options::host_config;

const LABELS: [&str; 2] = ["velnor", "ubuntu-26.04-scale-set"];

fn official() -> String {
    host_config(None, "linux/amd64", "ubuntu-26.04-scale-set", &LABELS)
}

fn with_runtime(line: &str) -> String {
    let text = official();
    assert!(text.contains("max_jobs = 1\n"));
    text.replacen("max_jobs = 1\n", &format!("max_jobs = 1\n{line}"), 1)
}

#[test]
fn a_job_may_run_six_hours_unless_the_config_says_otherwise() -> Result<(), HostError> {
    let parsed = HostConfig::parse(&official())?;
    assert_eq!(parsed.host.max_job_runtime_secs, 21_600);
    let set = HostConfig::parse(&with_runtime("max_job_runtime_secs = 90\n"))?;
    assert_eq!(set.host.max_job_runtime_secs, 90);
    Ok(())
}

#[test]
fn a_runtime_of_zero_or_more_than_a_week_is_refused() {
    for seconds in ["0", "604801"] {
        let text = with_runtime(&format!("max_job_runtime_secs = {seconds}\n"));
        assert_eq!(
            HostConfig::parse(&text),
            Err(HostError::Config),
            "{seconds}"
        );
    }
    assert!(HostConfig::parse(&with_runtime("max_job_runtime_secs = 604800\n")).is_ok());
}
