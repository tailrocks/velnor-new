// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{
    GRACE_VARIABLE, RUN_END, RUN_START, WAIT_FOR_RUN_OBSERVED, assert_withheld, finish, launch,
};
use crate::run_nextest::listed;
use std::time::Duration;

const LIST_DONE: &str = "list-done";

#[test]
fn a_listing_that_arrived_after_the_grace_is_withheld_when_the_capture_stalls_past_it() {
    let json = listed(&[("kept", &["alpha"])]);
    let mut run = launch(
        "early-bound-late-finish",
        &format!(
            "{WAIT_FOR_RUN_OBSERVED}sleep 1\nprintf '%s\\n' '{json}'\n: > \"$RUNNER_TEMP/{LIST_DONE}\"\nexit 0"
        ),
        &format!(
            "{RUN_START}{RUN_END}( until [ -e \"$RUNNER_TEMP/{LIST_DONE}\" ]; do sleep 0.05; done; sleep 0.5 ) &\n"
        ),
        &[
            (GRACE_VARIABLE, "500"),
            ("VELNOR_CI_RUN_PUMP_GRACE_MS", "30000"),
        ],
    );
    let (exited, stderr, written) = finish(&mut run, Duration::from_secs(60));
    assert!(exited, "{stderr}");
    assert_withheld(&written);
    assert!(
        stderr.contains(
            "velnor-ci: the early nextest list failed: it did not finish within 500 ms of the run ending"
        ),
        "{stderr}"
    );
}
