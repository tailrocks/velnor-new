// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;

use velnor_rust::LOCK_PATH;

use crate::facts::TestResult;
use crate::image_workflow::{SAMPLES, edited, image};

pub(crate) fn repin(view: &mut velnor_model::RepoView, pin: &str) -> TestResult {
    let lock = String::from_utf8(view.files.get(&LOCK_PATH).ok_or("no helper lock")?.clone())?;
    let current = lock
        .lines()
        .find_map(|line| line.strip_prefix("version = \"")?.strip_suffix('"'))
        .ok_or("no version in the helper lock")?
        .to_owned();
    view.files.insert(
        LOCK_PATH,
        lock.replace(&format!("version = \"{current}\""), &format!("version = \"{pin}\""))
            .into_bytes(),
    );
    Ok(())
}

const BELOW: [&str; 2] = ["0.1.123", "0.1.124"];
const AT_OR_ABOVE: [&str; 2] = ["0.1.125", "0.1.200"];

fn without_private_sources(text: &str) -> String {
    let mut skipping = false;
    let mut kept = String::new();
    for line in text.lines() {
        if line.starts_with("[private_sources]") {
            skipping = true;
        } else if skipping && (line.is_empty() || line.starts_with('[')) {
            skipping = false;
        }
        if !skipping {
            kept.push_str(line);
            kept.push('\n');
        }
    }
    kept
}

fn hosted(pin: &str) -> String {
    if AT_OR_ABOVE.contains(&pin) {
        "ubuntu-26.04".to_owned()
    } else {
        format!("ubuntu-{}", "latest")
    }
}

#[test]
fn the_image_jobs_that_take_the_control_runner_follow_the_gate_at_every_pin() -> TestResult {
    let mut seen = BTreeSet::new();
    for pin in BELOW.into_iter().chain(AT_OR_ABOVE) {
        for sample in SAMPLES {
            let mut view = edited(sample, |text| {
                without_private_sources(&text.replace(
                    "attestations = false\n",
                    "attestations = false\npr_only_checks = [\"DCO\"]\n",
                ))
            })?;
            repin(&mut view, pin)?;
            let workflow = image(&view)?;
            let jobs = workflow["jobs"].as_object().ok_or("no jobs")?;
            for (id, job) in jobs {
                let runs_on = job["runs-on"].as_str().unwrap_or_default();
                if runs_on.contains("scale-set") || runs_on.starts_with("${{") {
                    continue;
                }
                if runs_on.starts_with("ubuntu-") && !runs_on.contains("slim") {
                    assert_eq!(runs_on, hosted(pin), "{pin} {sample} {id}");
                    seen.insert(id.clone());
                }
            }
        }
    }
    for needed in ["image-gate", "image-exemptions", "image-changes"] {
        assert!(seen.contains(needed), "no asserted job {needed}: {seen:?}");
    }
    assert!(
        seen.iter().any(|id| id.ends_with("-authority")),
        "no authority job asserted: {seen:?}"
    );
    Ok(())
}
