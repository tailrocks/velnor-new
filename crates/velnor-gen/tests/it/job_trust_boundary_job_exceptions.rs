// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::job_trust_boundary_exceptions::{Class, Exception};

const QUALIFICATION: &str = "Accepted qualification: https://github.com/tailrocks/velnor-new/issues/3591#issuecomment-7533094612";
const QUALIFICATION_WRITE: &str = "Accepted qualification: a manual workflow_dispatch qualification job that holds actions write or id-token write runs the committed qualification scripts by design; no release or publish path; the whole job, its workflow header and its needs are tied to the committed view";
const IMAGE_BUILD_TOKEN: &str = "Accepted generated image build job (R10): the second tip gate runs with the read-only job token after the mise step that must read the repository config to build it; no secret and no write permission; the whole job is tied to the committed view";
const IMAGE_BUILD_SECRET: &str = "Accepted generated image build job (R4): the App key is read by one helper step, the minted token is revoked by the fetch step before the unisolated mise step, and no other step names the key; the whole job is tied to the committed view, which pins that order";
const IMAGE_PUBLISH_WRITE: &str = "Accepted class 1 guarded exception: the publish job holds packages write to push the image and runs the pinned build-push step by design; build/push split tracked in #3722; the whole job is tied to the committed view";
const RULESET: &str = "Accepted ruleset check: https://github.com/tailrocks/velnor-new/issues/3591#issuecomment-7532551438";
const IMAGE_PUBLISH: &str = concat!(
    "Accepted class 1 guarded exception; build/push split tracked in #3722: ",
    "https://github.com/tailrocks/velnor-new/issues/3591#issuecomment-7533436066"
);
const REUSABLE: &str = "Accepted reusable workflow: https://github.com/tailrocks/velnor-new/issues/3591#issuecomment-7533094612";

const fn job(workflow: &'static str, job: &'static str, class: Class, reason: &'static str, shape: &'static str) -> Exception {
    Exception { workflow, job, class, reason, shape }
}

const fn qualification_reason(class: Class) -> &'static str {
    match class {
        Class::Write => QUALIFICATION_WRITE,
        Class::Token | Class::Secret => QUALIFICATION,
    }
}


macro_rules! qualification_jobs {
    ($(($job:literal, $class:ident)),+ $(,)?) => {
        &[$(
            job("qualification/qualification.yml", $job, Class::$class, qualification_reason(Class::$class), concat!("qualification-", $job, ".json")),
            job("velnor-new/qualification.yml", $job, Class::$class, qualification_reason(Class::$class), concat!("qualification-", $job, ".json")),
            job("repository/qualification.yml", $job, Class::$class, qualification_reason(Class::$class), concat!("qualification-", $job, ".json")),
        )+]
    };
}

pub(crate) const QUALIFICATION_EXCEPTIONS: &[Exception] = qualification_jobs![
    ("cancel-service-check", Token),
    ("cancel-service-hosted", Token),
    ("cancel-service-scale-set", Token),
    ("stable-sources-producer-linux", Token),
    ("stable-sources-linux-warm", Token),
    ("stable-sources-linux-cold", Token),
    ("oidc-hosted", Write),
    ("oidc-scale-set", Write),
    ("artifacts-hosted", Write),
    ("artifacts-scale-set", Write),
    ("cache-hosted", Write),
    ("cache-scale-set", Write),
    ("cancel-service-hosted", Write),
    ("cancel-service-scale-set", Write),
    ("empty-cache-hosted", Write),
    ("empty-cache-scale-set", Write),
    ("mbx-cache-write-hosted", Write),
];

pub(crate) const JOB_EXCEPTIONS: &[Exception] = &[
    job("image-ghcr/image.yml", "image-cluster-svc-publish", Class::Secret, IMAGE_PUBLISH, "image-ghcr-image-image-cluster-svc-publish.json"),
    job("image-private-handoff/image.yml", "image-cluster-svc-publish", Class::Secret, IMAGE_PUBLISH, "image-private-handoff-image-image-cluster-svc-publish.json"),
    job("image-plain/image.yml", "image-plain-svc-publish", Class::Secret, IMAGE_PUBLISH, "image-plain-image-image-plain-svc-publish.json"),
    job("cancel-superseded-push/image.yml", "image-plain-svc-publish", Class::Secret, IMAGE_PUBLISH, "cancel-superseded-push-image-image-plain-svc-publish.json"),
    job("image-workspace/image.yml", "image-multi-bin-svc-publish", Class::Secret, IMAGE_PUBLISH, "image-workspace-image-image-multi-bin-svc-publish.json"),
    job("image-workspace/image.yml", "image-ops-job-publish", Class::Secret, IMAGE_PUBLISH, "image-workspace-image-image-ops-job-publish.json"),
    job("image-ghcr/image.yml", "image-cluster-svc-publish", Class::Write, IMAGE_PUBLISH_WRITE, "image-ghcr-image-image-cluster-svc-publish.json"),
    job("image-private-handoff/image.yml", "image-cluster-svc-publish", Class::Write, IMAGE_PUBLISH_WRITE, "image-private-handoff-image-image-cluster-svc-publish.json"),
    job("image-ghcr/image.yml", "image-cluster-svc-build", Class::Token, IMAGE_BUILD_TOKEN, "image-ghcr-image-image-cluster-svc-build.json"),
    job("image-private-handoff/image.yml", "image-cluster-svc-build", Class::Token, IMAGE_BUILD_TOKEN, "image-private-handoff-image-image-cluster-svc-build.json"),
    job("image-plain/image.yml", "image-plain-svc-build", Class::Token, IMAGE_BUILD_TOKEN, "image-plain-image-image-plain-svc-build.json"),
    job("cancel-superseded-push/image.yml", "image-plain-svc-build", Class::Token, IMAGE_BUILD_TOKEN, "cancel-superseded-push-image-image-plain-svc-build.json"),
    job("image-workspace/image.yml", "image-multi-bin-svc-build", Class::Token, IMAGE_BUILD_TOKEN, "image-workspace-image-image-multi-bin-svc-build.json"),
    job("image-ghcr/ci.yml", "rust", Class::Secret, IMAGE_BUILD_SECRET, "image-ghcr-ci-rust.json"),
    job("image-ghcr/image.yml", "image-cluster-svc-build", Class::Secret, IMAGE_BUILD_SECRET, "image-ghcr-image-image-cluster-svc-build.json"),
    job("declared-workflows/release-checks.yml", "assets", Class::Write, REUSABLE, "declared-workflows-release-checks-assets.json"),
    job("declared-workflows/release-checks.yml", "assets", Class::Token, REUSABLE, "declared-workflows-release-checks-assets.json"),
    job("qualification/tag-ruleset-drift.yml", "tag-ruleset-drift", Class::Token, RULESET, "tag-ruleset-drift.json"),
    job("qualification/tag-ruleset-drift.yml", "tag-ruleset-drift", Class::Secret, RULESET, "tag-ruleset-drift.json"),
    job("velnor-new/tag-ruleset-drift.yml", "tag-ruleset-drift", Class::Token, RULESET, "tag-ruleset-drift.json"),
    job("velnor-new/tag-ruleset-drift.yml", "tag-ruleset-drift", Class::Secret, RULESET, "tag-ruleset-drift.json"),
    job("repository/tag-ruleset-drift.yml", "tag-ruleset-drift", Class::Token, RULESET, "tag-ruleset-drift.json"),
    job("repository/tag-ruleset-drift.yml", "tag-ruleset-drift", Class::Secret, RULESET, "tag-ruleset-drift.json"),
];
