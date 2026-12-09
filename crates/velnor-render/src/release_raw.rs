// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_release::ReleaseTarget;
use velnor_release::{BinaryFormat, BinaryPlan};

use crate::release_assets::{STAGE, STAGE_SHELL, stem, versioned, word};
use crate::release_macho::{host_runnable, runs_natively};
use crate::release_steps::{shell_word, variables};
use crate::rules::RenderedStep;
use crate::rules::Trust;

pub(crate) fn bin_names(binary: &BinaryPlan) -> impl Iterator<Item = &str> {
    std::iter::once(binary.bin.as_str())
        .chain(binary.extra_bins.iter().map(|extra| extra.bin.as_str()))
}

const SIDECAR_PATTERN: &str =
    "\"\\\\A(?<sha256>[0-9a-f]{64})  \\\\Q\" + $asset + \"\\\\E\\\\n\\\\z\"";

pub(crate) fn raw_packaging(
    binary: &BinaryPlan,
    platform: ReleaseTarget,
    triple: &str,
    release_dir: &str,
    tag: &str,
    rustc: &str,
) -> Vec<RenderedStep> {
    let checksum = if binary.on_macos_runner(platform) {
        "shasum -a 256"
    } else {
        "sha256sum"
    };
    let staged = versioned(binary);
    let folder = staged.then(|| STAGE.to_owned());
    let (before, after) = binary
        .tag_pattern
        .as_str()
        .split_once("{{ version }}")
        .unwrap_or_default();
    let version = if after.is_empty() {
        format!("$tag[{}:]", before.len())
    } else {
        format!("$tag[{}:-{}]", before.len(), after.len())
    };
    bin_names(binary)
        .flat_map(|bin| {
            let name = stem(binary, bin, platform);
            let file = word(binary, &name);
            let sum = word(binary, &format!("{name}.sha256"));
            let rustc_file = word(binary, &format!("{name}.rustc"));
            let provenance = word(binary, &format!("{name}.provenance.json"));
            let copy_to = word(
                binary,
                &if staged {
                    format!("{STAGE_SHELL}/{name}")
                } else {
                    name.clone()
                },
            );
            let record = format!(
                "jq -e -R -s --arg repository \"$REPOSITORY\" --arg commit \"$COMMIT\" --arg tag \"$TAG\" --arg target {triple} --arg asset {file} --rawfile rust {rustc_file} '{{schema: 1}} + capture({SIDECAR_PATTERN}) + {{tag: $tag, version: {version}, repository: $repository, commit: $commit, target: $target, asset: $asset, toolchain: {{rust: $rust[0:-1]}}}}' {sum} > {provenance}"
            );
            let in_folder = |step: RenderedStep| RenderedStep {
                working_directory: folder.clone(),
                ..step
            };
            [
                RenderedStep::command(
                    format!("Name {bin} for {}", platform.file_suffix()),
                    format!("cp {release_dir}/{} {copy_to}", shell_word(bin)),
                    Trust::Generated,
                ),
                in_folder(RenderedStep::command(
                    format!("Checksum {name}"),
                    format!("{checksum} {file} > {sum}"),
                    Trust::Generated,
                )),
                in_folder(RenderedStep::command(
                    format!("Record the rustc version for {name}"),
                    format!("{rustc} > {rustc_file}"),
                    Trust::Generated,
                )),
                RenderedStep {
                    env: variables(&[
                        ("REPOSITORY", "${{ github.repository }}"),
                        ("COMMIT", "${{ steps.source.outputs.commit }}"),
                        ("TAG", tag),
                    ]),
                    ..in_folder(RenderedStep::command(format!("Record provenance of {name}"), record, Trust::Generated))
                },
            ]
        })
        .collect()
}

pub(crate) fn smoke_steps(
    binary: &BinaryPlan,
    platform: ReleaseTarget,
    release_dir: &str,
    tag: &str,
) -> Vec<RenderedStep> {
    let version = if platform.is_linux() {
        binary.smoke
    } else {
        runs_natively(binary, platform) && (binary.format == BinaryFormat::Archive || binary.smoke)
    };
    if !version {
        return Vec::new();
    }
    let guard = host_runnable(binary, platform);
    let raw = binary.format == BinaryFormat::Raw;
    let name = if raw {
        stem(binary, &binary.bin, platform)
    } else {
        binary.bin.clone()
    };
    let executable = if raw {
        word(binary, &format!("./{name}"))
    } else {
        format!("{release_dir}/{name}")
    };
    let in_folder = |step: RenderedStep| RenderedStep {
        working_directory: (raw && versioned(binary)).then(|| STAGE.to_owned()),
        ..step
    };
    let mut steps = vec![RenderedStep {
        condition: guard.clone(),
        ..in_folder(RenderedStep::command(
            format!("Run {name}"),
            format!("{executable} --version"),
            Trust::Configured,
        ))
    }];
    if binary.smoke {
        steps.push(RenderedStep {
            condition: guard,
            env: variables(&[("TAG", tag)]),
            ..in_folder(RenderedStep::command(
                format!("Check the tag against the version of {name}"),
                format!("{executable} check-tag \"$TAG\""),
                Trust::Configured,
            ))
        });
    }
    steps
}
