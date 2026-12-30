// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::helper_gates::MBX_REMOTE_ACTION_HELPER;

use crate::helper_steps::MBX_ACTION_SHA;
use crate::pinned_actions::{MR_BOXINGTON, MR_BOXINGTON_V1101, PINNED_ACTIONS};
use crate::release_steps::{APP_TOKEN_COMMIT, APP_TOKEN_VERSION, TOOLCHAIN};
use crate::rules::APP_TOKEN_ACTION;
use crate::steps::{CACHE_RESTORE, CACHE_SAVE, CHECKOUT, DOWNLOAD_ARTIFACT, MISE, UPLOAD_ARTIFACT};

/// One third-party action commit the renderer emits. `tag` is the version the
/// renderer records next to the commit, or `None` when it records only the commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RenderedPin {
    pub action: &'static str,
    pub commit: &'static str,
    pub tag: Option<&'static str>,
    pub helper_floor: Option<(u64, u64, u64)>,
}

/// Every third-party action pin the renderer can emit. The guard test in
/// `velnor-gen` compares each entry with `.velnor/version-policy.toml`, and
/// checks that no 40-character commit literal in this crate is missing here.
#[must_use]
pub fn rendered_pins() -> Vec<RenderedPin> {
    let tagged = PINNED_ACTIONS
        .iter()
        .filter(|pin| pin.action != MR_BOXINGTON.action)
        .map(|pin| RenderedPin {
            action: pin.action,
            commit: pin.commit,
            tag: Some(pin.tag),
            helper_floor: None,
        });
    let commit_only = [
        CHECKOUT,
        MISE,
        UPLOAD_ARTIFACT,
        DOWNLOAD_ARTIFACT,
        CACHE_RESTORE,
        CACHE_SAVE,
    ]
    .into_iter()
    .map(|uses| split_uses(uses, None));
    let extra = [
        RenderedPin {
            action: APP_TOKEN_ACTION,
            commit: APP_TOKEN_COMMIT,
            tag: Some(APP_TOKEN_VERSION),
            helper_floor: None,
        },
        RenderedPin {
            action: MR_BOXINGTON.action,
            commit: MBX_ACTION_SHA,
            tag: Some(MR_BOXINGTON.tag),
            helper_floor: Some(MBX_REMOTE_ACTION_HELPER.first()),
        },
        RenderedPin {
            action: MR_BOXINGTON_V1101.action,
            commit: MR_BOXINGTON_V1101.commit,
            tag: Some(MR_BOXINGTON_V1101.tag),
            helper_floor: None,
        },
    ];
    tagged.chain(commit_only).chain(extra).collect()
}

#[must_use]
pub fn release_toolchain() -> &'static str {
    TOOLCHAIN
}

fn split_uses(uses: &'static str, tag: Option<&'static str>) -> RenderedPin {
    let (action, commit) = uses.split_once('@').unwrap_or((uses, ""));
    RenderedPin {
        action,
        commit,
        tag,
        helper_floor: None,
    }
}
