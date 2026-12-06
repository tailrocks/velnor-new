// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::When;

use crate::gate::{NOT_CANCELLED, POST_MERGE_EVENTS, SETUP_DONE, TOOLS_VERIFY_STEP};

pub(crate) fn parts(when: When, after_setup: bool, parts: &mut Vec<String>) {
    parts.push(NOT_CANCELLED.to_owned());
    if after_setup {
        parts.push(SETUP_DONE.to_owned());
    }
    if matches!(
        when,
        When::NotCancelledVerifiedTools | When::NotCancelledPostMergeVerifiedTools
    ) {
        parts.push(format!("steps.{TOOLS_VERIFY_STEP}.outcome == 'success'"));
    }
    if matches!(
        when,
        When::NotCancelledPostMerge | When::NotCancelledPostMergeVerifiedTools
    ) {
        parts.push(POST_MERGE_EVENTS.to_owned());
    }
}
