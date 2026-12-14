// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{CI_AUTO_LABEL, CI_RUN_LABEL, PrRun};

use super::{
    FORK_REPOSITORY, IS_PULL_REQUEST, IS_PULL_REQUEST_NOT, NOT_CARRIED_EVENT, NOT_DRAFT,
    PULL_REQUEST_LABELS,
    RELATED_EVENT, SAME_REPOSITORY,
};

pub(super) fn has_label(label: &str) -> String {
    format!("contains({PULL_REQUEST_LABELS}, '{label}')")
}

fn requested_here() -> String {
    format!(
        "({FORK_REPOSITORY} || ({SAME_REPOSITORY} && ({} || {})))",
        has_label(CI_RUN_LABEL),
        has_label(CI_AUTO_LABEL)
    )
}

pub(crate) fn optional_cache_verdict_setup() -> String {
    let mandatory = pr_parts(PrRun::RequestedOrIgnored).join(" && ");
    format!("${{{{ !({mandatory}) }}}}")
}

pub(crate) fn event_test(pr: PrRun) -> Option<&'static str> {
    match pr {
        PrRun::Related => Some(RELATED_EVENT),
        PrRun::NotCarried => Some(NOT_CARRIED_EVENT),
        _ => None,
    }
}

pub(crate) fn pr_parts(pr: PrRun) -> Vec<String> {
    match pr {
        PrRun::Always => Vec::new(),
        PrRun::Ready => vec![NOT_DRAFT.to_owned()],
        PrRun::Quick => vec![NOT_DRAFT.to_owned(), RELATED_EVENT.to_owned()],
        PrRun::Related => vec![RELATED_EVENT.to_owned()],
        PrRun::NotCarried => vec![NOT_CARRIED_EVENT.to_owned()],
        PrRun::NotCarriedReady => vec![NOT_DRAFT.to_owned(), NOT_CARRIED_EVENT.to_owned()],
        PrRun::Carried => vec![IS_PULL_REQUEST.to_owned(), format!("!{NOT_CARRIED_EVENT}")],
        PrRun::CacheVerdictSetup => {
            let mandatory = pr_parts(PrRun::RequestedOrIgnored).join(" && ");
            vec![format!(
                "(({mandatory}) || ({IS_PULL_REQUEST} && {SAME_REPOSITORY} && {RELATED_EVENT}))"
            )]
        }
        PrRun::RequestedOrIgnored => vec![
            NOT_DRAFT.to_owned(),
            format!(
                "(!({RELATED_EVENT}) || {IS_PULL_REQUEST_NOT} || {})",
                requested_here()
            ),
        ],
        PrRun::Ignored => vec![
            IS_PULL_REQUEST.to_owned(),
            NOT_DRAFT.to_owned(),
            format!("!({RELATED_EVENT})"),
        ],
        PrRun::Requested => vec![
            NOT_DRAFT.to_owned(),
            RELATED_EVENT.to_owned(),
            format!("({IS_PULL_REQUEST_NOT} || {})", requested_here()),
        ],
        PrRun::Unrequested => vec![
            IS_PULL_REQUEST.to_owned(),
            NOT_DRAFT.to_owned(),
            format!("!{}", requested_here()),
        ],
    }
}
