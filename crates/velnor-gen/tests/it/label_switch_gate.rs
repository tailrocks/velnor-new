// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{ReleaseRunners, RepoView};

use crate::facts::TestResult;
use crate::pipeline::{pin_helper, view, workflow};
use crate::pr_ci::{LABEL_CONFIG, render};

const BELOW: &str = "0.1.124";
const AT: &str = "0.1.128";

fn runs_on(text: &str) -> Vec<&str> {
    text.lines()
        .filter_map(|line| line.trim().strip_prefix("runs-on: "))
        .collect()
}

fn declared(pin: &str, label: &str) -> Result<String, String> {
    let config = format!("{LABEL_CONFIG}runner = '{label}'\nhosted = true\n");
    let mut repo: RepoView =
        view(&["Cargo.toml"], Some(config.as_bytes())).map_err(|error| error.to_string())?;
    pin_helper(&mut repo, pin).map_err(|error| error.to_string())?;
    workflow(&repo).map_err(|error| error.to_string())
}

#[test]
fn at_a_helper_below_the_switch_the_default_runners_are_the_legacy_hosted_label() -> TestResult {
    let legacy = ReleaseRunners::BelowHelperGate.hosted();
    let text = render(BELOW, LABEL_CONFIG)?;
    let labels = runs_on(&text);
    assert!(labels.contains(&legacy), "{labels:?}");
    assert!(
        labels.iter().all(|label| !label.starts_with("ubuntu-26.04")),
        "{labels:?}"
    );
    Ok(())
}

#[test]
fn at_a_helper_at_the_switch_the_default_runners_are_ubuntu_26_04_and_the_legacy_label_is_refused()
-> TestResult {
    let legacy = ReleaseRunners::BelowHelperGate.hosted();
    let text = render(AT, LABEL_CONFIG)?;
    let labels = runs_on(&text);
    assert!(labels.contains(&"ubuntu-26.04"), "{labels:?}");
    assert!(!labels.contains(&legacy), "{labels:?}");
    let message = declared(AT, legacy)
        .err()
        .ok_or("the legacy label was accepted")?;
    assert!(message.contains("is refused"), "{message}");
    assert!(message.contains("use \"ubuntu-26.04\""), "{message}");
    Ok(())
}
