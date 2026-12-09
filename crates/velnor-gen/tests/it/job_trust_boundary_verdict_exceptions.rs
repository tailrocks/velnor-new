// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::job_trust_boundary_exceptions::{Exception, Guard};

const STAGED: &str = "Listed in the doc's Remaining same-job gaps: a self-check of the staged directory in the build job; the publish job verifies the downloaded artifact again";
const TOOLS: &str = "Listed in the doc's Remaining same-job gaps: follows the generated rustup toolchain install, a fixed generator command the classifier does not recognise";

const fn staged(workflow: &'static str, job: &'static str, step: &'static str) -> Exception {
    Exception { workflow, job, step, guard: Guard::Listed, violation: "verdict", reason: STAGED }
}

pub(crate) const VERDICT_EXCEPTIONS: &[Exception] = &[
    staged("image-ghcr/image.yml", "image-cluster-svc-build", "Check that the cluster-svc directory is unchanged right before the upload"),
    staged("image-plain/image.yml", "image-plain-svc-build", "Check that the plain-svc directory is unchanged right before the upload"),
    staged("image-private-handoff/image.yml", "image-cluster-svc-build", "Check that the cluster-svc directory is unchanged right before the upload"),
    staged("image-workspace/image.yml", "image-multi-bin-svc-build", "Check that the multi-bin-svc directory is unchanged right before the upload"),
    staged("image-workspace/image.yml", "image-multi-bin-svc-build", "Check that the ops-job directory is unchanged right before the upload"),
    Exception {
        workflow: "image-private-handoff/ci.yml",
        job: "rust",
        step: "Verify tools",
        guard: Guard::Listed,
        violation: "verdict",
        reason: TOOLS,
    },
];
