// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::When;

use crate::gate::{
    IS_PULL_REQUEST_NOT, NOT_CANCELLED, ON_DEFAULT_BRANCH, POST_MERGE_EVENTS, SAME_REPOSITORY,
    SAVING_EVENTS, SETUP_DONE, TOOLS_VERIFY_STEP,
};

pub(crate) fn verified_term(when: When) -> Option<String> {
    matches!(
        when,
        When::NotCancelledVerifiedTools
            | When::NotCancelledPostMergeVerifiedTools
            | When::FetchSourcesVerifiedTools
    )
    .then(|| format!("steps.{TOOLS_VERIFY_STEP}.outcome == 'success'"))
}

pub(crate) fn parts(when: When, after_setup: bool, parts: &mut Vec<String>) {
    parts.push(NOT_CANCELLED.to_owned());
    if after_setup {
        parts.push(SETUP_DONE.to_owned());
    }
    parts.extend(verified_term(when));
    if matches!(
        when,
        When::NotCancelledPostMerge | When::NotCancelledPostMergeVerifiedTools
    ) {
        parts.push(POST_MERGE_EVENTS.to_owned());
    }
}

pub(crate) fn folded(when: When) -> Vec<String> {
    let mut parts = vec![NOT_CANCELLED.to_owned()];
    if when == When::FoldedVerifiedTools {
        parts.push(format!("steps.{TOOLS_VERIFY_STEP}.outcome != 'failure'"));
    }
    parts
}

pub(crate) fn publishes(when: When, parts: &mut Vec<String>) {
    parts.push(NOT_CANCELLED.to_owned());
    parts.push(format!("({IS_PULL_REQUEST_NOT} || {SAME_REPOSITORY})"));
    if when == When::PublishesCheckBeforeMerge {
        parts.push(format!("!({ON_DEFAULT_BRANCH} && {SAVING_EVENTS})"));
    }
}
