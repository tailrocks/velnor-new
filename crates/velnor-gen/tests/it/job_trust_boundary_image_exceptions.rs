// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::job_trust_boundary_exceptions::{Exception, Guard};

const REASON: &str = concat!(
    "Accepted class 1 guarded exception; build/push split tracked in #3722: ",
    "https://github.com/tailrocks/velnor-new/issues/3591#issuecomment-7533436066"
);

pub(crate) const IMAGE_EXCEPTIONS: &[Exception] = &[
    Exception {
        workflow: "image-ghcr/image.yml",
        job: "image-cluster-svc-publish",
        step: "Build and push the cluster-svc image",
        guard: Guard::ImagePublish,
        violation: "secret",
        reason: REASON,
        shape: "image-ghcr-image-image-cluster-svc-publish.json",
    },
    Exception {
        workflow: "image-private-handoff/image.yml",
        job: "image-cluster-svc-publish",
        step: "Build and push the cluster-svc image",
        guard: Guard::ImagePublish,
        violation: "secret",
        reason: REASON,
        shape: "image-private-handoff-image-image-cluster-svc-publish.json",
    },
    Exception {
        workflow: "image-plain/image.yml",
        job: "image-plain-svc-publish",
        step: "Build and push the plain-svc image",
        guard: Guard::ImagePublish,
        violation: "secret",
        reason: REASON,
        shape: "image-plain-image-image-plain-svc-publish.json",
    },
    Exception {
        workflow: "image-workspace/image.yml",
        job: "image-multi-bin-svc-publish",
        step: "Build and push the multi-bin-svc image",
        guard: Guard::ImagePublish,
        violation: "secret",
        reason: REASON,
        shape: "image-workspace-image-image-multi-bin-svc-publish.json",
    },
    Exception {
        workflow: "image-workspace/image.yml",
        job: "image-ops-job-publish",
        step: "Build and push the ops-job image",
        guard: Guard::ImagePublish,
        violation: "secret",
        reason: REASON,
        shape: "image-workspace-image-image-ops-job-publish.json",
    },
];
