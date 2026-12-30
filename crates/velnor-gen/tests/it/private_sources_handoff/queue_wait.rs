// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::hold::{QUEUE, argument, guard_trees, queue_wait, running, with_line};
use super::{HANDOFF_SECTION, PRODUCER};
use crate::facts::TestResult;

#[test]
fn queue_wait_floor_is_rendered_only_for_hosted_or_opted_in_producers() -> TestResult {
    let self_hosted = with_line("runner = 'ubuntu-26.04-scale-set'\n");
    let self_hosted_hold = with_line("runner = 'ubuntu-26.04-scale-set'\nhold = true\n");
    let explicit_runner = with_line("runner = 'ubuntu-26.04'\n");
    let explicit_runner_hold = with_line("runner = 'ubuntu-26.04'\nhold = true\n");
    let disabled = with_line("hold = false\n");
    for (case, section, queue, has_hold, timeout) in [
        ("hosted", HANDOFF_SECTION, Some(120), true, 210),
        ("hosted disabled", disabled.as_str(), Some(120), false, 135),
        ("self-hosted", self_hosted.as_str(), None, false, 75),
        ("self-hosted hold", self_hosted_hold.as_str(), Some(120), true, 210),
        ("explicit runner", explicit_runner.as_str(), None, false, 75),
        ("explicit runner hold", explicit_runner_hold.as_str(), Some(120), true, 210),
    ] {
        for (name, tree) in guard_trees(section, QUEUE)? {
            let producer = &tree["jobs"][PRODUCER];
            let budget = running(producer, "sources budget ").ok_or("no budget")?;
            let seal = running(producer, "sources seal ").ok_or("no seal")?;
            let hold = running(producer, "sources hold ");
            assert_eq!(queue_wait(budget)?, queue, "{case} {name} budget");
            assert_eq!(queue_wait(seal)?, queue, "{case} {name} seal");
            assert_eq!(
                producer["timeout-minutes"].as_u64(),
                Some(timeout),
                "{case} {name}"
            );
            if has_hold {
                let hold = hold.ok_or_else(|| format!("{case} {name}: no hold"))?;
                assert_eq!(queue_wait(hold)?, queue, "{case} {name} hold");
                assert_eq!(argument(hold, "--minutes")?, 60, "{case} {name}");
                assert_eq!(
                    argument(hold, "--until-job-minute")?,
                    205,
                    "{case} {name}"
                );
                assert_eq!(
                    argument(budget, "--hold-minutes")?,
                    60,
                    "{case} {name}"
                );
            } else {
                assert!(hold.is_none(), "{case} {name}: {producer}");
            }
        }
    }
    Ok(())
}

