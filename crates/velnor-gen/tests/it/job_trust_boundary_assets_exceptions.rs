// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::job_trust_boundary_exceptions::{Exception, Guard};

const REASON: &str = "Accepted reusable workflow: https://github.com/tailrocks/velnor-new/issues/3591#issuecomment-7533094612";

pub(crate) const ASSETS_EXCEPTIONS: &[Exception] = &[
    Exception {
        workflow: "declared-workflows/release-checks.yml",
        job: "assets",
        step: "reusable workflow",
        guard: Guard::BuildAssets,
        violation: "provenance",
        reason: REASON,
        shape: "declared-workflows-release-checks-assets.json",
    },
    Exception {
        workflow: "declared-workflows/release-checks.yml",
        job: "assets",
        step: "reusable workflow",
        guard: Guard::BuildAssets,
        violation: "token",
        reason: REASON,
        shape: "declared-workflows-release-checks-assets.json",
    },
];
