// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::release::DEFAULT_BRANCH;
use crate::release_steps::variables;
use crate::rules::RenderedStep;

pub(super) fn on_the_default_branch() -> RenderedStep {
    RenderedStep {
        name: "Move the verified commit onto the default branch".to_owned(),
        env: variables(&[("BRANCH", DEFAULT_BRANCH)]),
        run: Some("git switch --force-create \"$BRANCH\"".to_owned()),
        ..RenderedStep::generated()
    }
}
