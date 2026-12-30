// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_release::{BinaryPlan, ReleaseRunners};

use crate::pinned_actions::ATTEST_BUILD_PROVENANCE;
use crate::release_assets::{assets, bind_version, read_version, word};
use crate::release_binaries::{
    DIST, PUBLISH_TIMEOUT_MINUTES, SUMS_FILE, artifact, behind_the_gate, download,
};
use crate::release_context::package_tag;
use crate::release_steps::{permissions, run_step, variables};
use crate::rules::{RenderedJob, RenderedStep, Trust, Value};

pub(crate) const GH_VERSION: &str = "2.104.0";
pub(crate) const GH_LINUX_X64_SHA256_OF_GH_VERSION: &str =
    "98cb101ad87dbbd3f6b2f2bfcbd43197ccd07643140121d8a9cfaa91eadbc24e";

pub(crate) fn gh_archive() -> String {
    format!("gh_{GH_VERSION}_linux_amd64")
}

pub(crate) fn gh_program() -> String {
    format!("\"$RUNNER_TEMP/{}/bin/gh\"", gh_archive())
}

pub(crate) fn pinned_gh_steps() -> Vec<RenderedStep> {
    let name = gh_archive();
    [
        (
            "Download gh",
            format!(
                "curl --fail --silent --show-error --location --output \"$RUNNER_TEMP/gh.tar.gz\" https://github.com/cli/cli/releases/download/v{GH_VERSION}/{name}.tar.gz"
            ),
        ),
        (
            "Write the gh digest",
            format!(
                "printf '%s  %s/gh.tar.gz\\n' {GH_LINUX_X64_SHA256_OF_GH_VERSION} \"$RUNNER_TEMP\" > \"$RUNNER_TEMP/gh.sha256\""
            ),
        ),
        (
            "Verify the gh digest",
            "sha256sum --check \"$RUNNER_TEMP/gh.sha256\"".to_owned(),
        ),
        (
            "Unpack gh",
            format!(
                "tar --extract --gzip --file \"$RUNNER_TEMP/gh.tar.gz\" --directory \"$RUNNER_TEMP\" {name}/bin/gh"
            ),
        ),
    ]
    .into_iter()
    .map(|(step, run)| run_step(step, run, Vec::new()))
    .collect()
}

/// The `sums-<package>` step that attests every archive and `SHA256SUMS`.
pub(crate) fn attest(binary: &BinaryPlan) -> RenderedStep {
    provenance(format!("Attest the build provenance of {}", binary.package))
}

pub(crate) fn provenance(name: String) -> RenderedStep {
    RenderedStep {
        with: vec![("subject-path".to_owned(), Value::Text(format!("{DIST}/*")))],
        ..ATTEST_BUILD_PROVENANCE.step(name, Trust::Generated)
    }
}

/// The `verify-<package>` job: the pinned `gh` runs with a token that reads
/// attestations and nothing else, and `publish-<package>` needs it.
pub(crate) fn verify(binary: &BinaryPlan, runners: ReleaseRunners) -> RenderedJob {
    let mut steps: Vec<RenderedStep> = binary
        .platforms
        .iter()
        .map(|platform| download(artifact(binary, *platform)))
        .collect();
    steps.push(download(format!("{}-sums", binary.package)));
    steps.extend(read_version(binary, &package_tag(binary)));
    steps.extend(verifications(binary));
    bind_version(&mut steps);
    RenderedJob {
        permissions: permissions(&[("attestations", "read")]),
        runs_on: runners.hosted().to_owned(),
        timeout_minutes: PUBLISH_TIMEOUT_MINUTES,
        steps,
        ..behind_the_gate(
            format!("verify-{}", binary.package),
            binary,
            vec![format!("sums-{}", binary.package)],
        )
    }
}

/// The steps that verify every asset before it is published.
///
/// Each path goes through `word`, so a versioned asset name keeps its
/// `${VERSION}` reference inside double quotes (see #1599).
pub(crate) fn verifications(binary: &BinaryPlan) -> Vec<RenderedStep> {
    verification_steps(
        assets(binary)
            .into_iter()
            .chain([SUMS_FILE.to_owned()])
            .map(|name| {
                let path = word(binary, &format!("{DIST}/{name}"));
                (name, path)
            })
            .collect(),
    )
}

pub(crate) fn verification_steps(paths: Vec<(String, String)>) -> Vec<RenderedStep> {
    let mut steps = pinned_gh_steps();
    steps.extend(
        paths
            .into_iter()
            .map(|(name, path)| verification_step(&name, &path)),
    );
    steps
}

fn verify_command(path: &str) -> String {
    format!(
        "{} attestation verify {path} --repo \"$GITHUB_REPOSITORY\" --source-digest \"$GITHUB_SHA\" --source-ref \"$GITHUB_REF\" --signer-workflow \"$GITHUB_REPOSITORY/.github/workflows/release.yml\" --signer-digest \"$GITHUB_SHA\" --deny-self-hosted-runners",
        gh_program()
    )
}

pub(crate) fn verification_step(name: &str, path: &str) -> RenderedStep {
    RenderedStep {
        name: format!("Verify the build provenance of {name}"),
        env: variables(&[("GH_TOKEN", "${{ github.token }}")]),
        run: Some(verify_command(path)),
        ..RenderedStep::generated()
    }
}

pub(crate) fn listed_verification_step(name: &str, dir: &str, path: &str) -> RenderedStep {
    RenderedStep {
        run: Some(format!(
            "velnor-ci release verify-listed --dir={dir} --file={name} -- {}",
            verify_command(path)
        )),
        ..verification_step(name, path)
    }
}
