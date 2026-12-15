// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_release::{BinaryFormat, BinaryPlan, ReleaseTarget};

use crate::release_assets::{STAGE, stem, versioned, word};
use crate::release_raw::bin_names;
use crate::release_steps::expression;
use crate::rules::RenderedStep;
use crate::rules::Trust;

const MACHO_STEP: &str = "macho";

const fn arch(platform: ReleaseTarget) -> &'static str {
    match platform {
        ReleaseTarget::MacosX64 => "x86_64",
        ReleaseTarget::MacosArm64 | ReleaseTarget::LinuxX64 | ReleaseTarget::LinuxArm64 => "arm64",
    }
}

pub(crate) fn runs_natively(binary: &BinaryPlan, platform: ReleaseTarget) -> bool {
    binary.on_macos_runner(platform) && platform == ReleaseTarget::MacosArm64
}

pub(crate) fn host_runnable(binary: &BinaryPlan, platform: ReleaseTarget) -> Option<String> {
    runs_natively(binary, platform).then(|| {
        expression(&format!(
            "steps.{MACHO_STEP}.outputs.host_runnable == 'true'"
        ))
    })
}

pub(crate) fn macho_steps(
    binary: &BinaryPlan,
    platform: ReleaseTarget,
    release_dir: &str,
) -> Vec<RenderedStep> {
    if !binary.checks_macho(platform) {
        return Vec::new();
    }
    let raw = binary.format == BinaryFormat::Raw;
    bin_names(binary)
        .enumerate()
        .map(|(index, bin)| {
            let name = if raw {
                stem(binary, bin, platform)
            } else {
                bin.to_owned()
            };
            let executable = if raw {
                word(binary, &format!("./{name}"))
            } else {
                format!("{release_dir}/{name}")
            };
            let main = index == 0 && runs_natively(binary, platform);
            RenderedStep {
                id: main.then(|| MACHO_STEP.to_owned()),
                working_directory: (raw && versioned(binary)).then(|| STAGE.to_owned()),
                ..RenderedStep::command(
                    format!("Check the Mach-O of {name}"),
                    format!(
                        "velnor-ci release check-macho {executable} --arch={} --deployment-target={}{}",
                        arch(platform),
                        binary.macos_deployment_target,
                        if main { " --report-host-runnable" } else { "" }
                    ),
                    Trust::Generated,
                )
            }
        })
        .collect()
}
