// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

//! Every key `.velnor/release.toml` accepts, with the first `velnor-ci` that parses it.

use super::{ConfigFile::Release, KeyGate, gate, gate_filled, gate_value};
use velnor_model::helper_gates::{HELPER_MINIMUM, MACHO_HELPER};

pub(super) const RELEASE: &[KeyGate] = &[
    gate(Release, "after", HELPER_MINIMUM.patch()),
    gate(Release, "attest", 98).via("29d96c9839"),
    gate(Release, "binaries", HELPER_MINIMUM.patch()),
    gate(Release, "binaries.asset_name", 90).via("995c8bed14"),
    gate(Release, "binaries.attest", 91).via("6e2760b0b1"),
    gate(Release, "binaries.bin", HELPER_MINIMUM.patch()),
    gate(Release, "binaries.bins", 90).via("995c8bed14"),
    gate(Release, "binaries.bins.bin", 90).via("995c8bed14"),
    gate(Release, "binaries.bins.package", 90).via("995c8bed14"),
    gate(Release, "binaries.build_setup", 125).via("b8d9e89eee"),
    gate(Release, "binaries.checksum_files", 92).via("3cd39fe1cf"),
    gate(Release, "binaries.commit_file", 92).via("3cd39fe1cf"),
    gate(Release, "binaries.format", 88).via("6ae7e88a95"),
    gate(Release, "binaries.include", 90).via("995c8bed14"),
    gate(Release, "binaries.member_digests", 93).via("b7eb11f0d9"),
    gate(Release, "binaries.optional_platforms", 110).via("465ddbe955"),
    gate_value(
        Release,
        "binaries.optional_platforms",
        "macos-x64",
        MACHO_HELPER.patch(),
    ),
    gate(
        Release,
        "binaries.macos_deployment_target",
        MACHO_HELPER.patch(),
    ),
    gate(Release, "binaries.macos_runner", MACHO_HELPER.patch()),
    gate(Release, "binaries.package", HELPER_MINIMUM.patch()),
    gate(Release, "binaries.platforms", HELPER_MINIMUM.patch()),
    gate_value(
        Release,
        "binaries.platforms",
        "macos-x64",
        MACHO_HELPER.patch(),
    ),
    gate(Release, "binaries.profile", 86).via("6700a81907"),
    gate(Release, "binaries.smoke", 92).via("3cd39fe1cf"),
    gate(Release, "binaries.target", 92).via("3cd39fe1cf"),
    gate(Release, "checks", 90).via("995c8bed14"),
    gate(Release, "checks.artifacts", 90).via("995c8bed14"),
    gate(Release, "checks.before", 90).via("995c8bed14"),
    gate(Release, "checks.name", 90).via("995c8bed14"),
    gate(Release, "checks.needs", 90).via("995c8bed14"),
    gate(Release, "checks.permissions", 90).via("995c8bed14"),
    gate(Release, "checks.run", 90).via("995c8bed14"),
    gate(Release, "checks.runs_on", 90).via("995c8bed14"),
    gate(Release, "checks.timeout_minutes", 90).via("995c8bed14"),
    gate(Release, "checksums_file", 98).via("29d96c9839"),
    gate(Release, "commit_file", 98).via("29d96c9839"),
    gate(Release, "family_required_checks", 99).via("5abfdcc6d8"),
    gate(Release, "family_tag", 85).via("bd00dd340b"),
    gate(Release, "family_trigger", 98).via("29d96c9839"),
    gate_filled(Release, "pr_only_checks", 82).via("41e7beb8c3"),
    gate(Release, "release_app_slug", 125).via("a2adf44b42"),
    gate(Release, "roots", HELPER_MINIMUM.patch()),
    gate(Release, "zigbuild_tools_task", HELPER_MINIMUM.patch()),
];
