// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_release::{HomebrewError, MacosVersion, parse_config};

use super::refusals::{Refusal, identity_refusals, tag_refusals};
use super::{ARM, HEADER, IDENTITY, INTEL, LINUX, document, keys, platforms, widget, with_test};

fn asset(value: &str) -> HomebrewError {
    HomebrewError::InvalidAsset {
        formula: widget(),
        platform: "linux-x64".to_owned(),
        asset: value.to_owned(),
    }
}

fn manifest(value: &str) -> HomebrewError {
    HomebrewError::InvalidManifest {
        formula: widget(),
        path: value.to_owned(),
    }
}

fn below(value: &str, major: u16, minor: u8) -> HomebrewError {
    HomebrewError::DeploymentTargetBelowMinimum {
        formula: widget(),
        value: value.to_owned(),
        minimum: MacosVersion { major, minor },
    }
}

fn platform_refusals() -> Vec<Refusal> {
    let both = format!("{LINUX}{ARM}");
    let intel = format!("{LINUX}{INTEL}");
    let riscv = format!("{LINUX}linux-riscv = \"widget-riscv.tar.gz\"\n");
    let shared = format!("{LINUX}linux-arm64 = \"widget-x86_64-unknown-linux-musl.tar.gz\"\n");
    let target = |value: &str, platforms: &str| {
        document(
            &format!("macos_deployment_target = \"{value}\"\n"),
            platforms,
        )
    };
    vec![
        (
            "an unknown platform",
            platforms(&riscv),
            HomebrewError::UnknownPlatform {
                formula: widget(),
                platform: "linux-riscv".to_owned(),
            },
        ),
        (
            "no platforms",
            platforms(""),
            HomebrewError::NoPlatforms { formula: widget() },
        ),
        (
            "no linux-x64",
            platforms(ARM),
            HomebrewError::MissingLinuxX64 { formula: widget() },
        ),
        (
            "an asset with a leading dot",
            platforms("linux-x64 = \".widget.tar.gz\"\n"),
            asset(".widget.tar.gz"),
        ),
        (
            "an asset with a leading dash",
            platforms("linux-x64 = \"-widget.tar.gz\"\n"),
            asset("-widget.tar.gz"),
        ),
        (
            "an asset that is not a tar.gz",
            platforms("linux-x64 = \"widget.zip\"\n"),
            asset("widget.zip"),
        ),
        (
            "one template on two platforms",
            platforms(&shared),
            HomebrewError::DuplicateAsset {
                formula: widget(),
                asset: "widget-x86_64-unknown-linux-musl.tar.gz".to_owned(),
            },
        ),
        (
            "a deployment target without a minor",
            target("11", &both),
            HomebrewError::InvalidDeploymentTarget {
                formula: widget(),
                value: "11".to_owned(),
            },
        ),
        (
            "arm64 below its minimum",
            target("10.12", &both),
            below("10.12", 11, 0),
        ),
        (
            "Intel below its minimum",
            target("10.11", &intel),
            below("10.11", 10, 12),
        ),
        (
            "a deployment target on a Linux-only formula",
            target("12.0", LINUX),
            HomebrewError::DeploymentTargetNeedsMacos { formula: widget() },
        ),
    ]
}

fn key_refusals() -> Vec<Refusal> {
    let many = (0..33)
        .map(|index| format!("\"lib{index}\""))
        .collect::<Vec<_>>()
        .join(", ");
    let package = |value: &str| keys(&format!("linux_packages = [{value}]\n"));
    let query = "crates/w/Cargo.toml?ref=main&ignored=Cargo.toml";
    vec![
        (
            "an upper-case runtime package",
            package("\"Libfoo\""),
            HomebrewError::InvalidLinuxPackage {
                formula: widget(),
                value: "Libfoo".to_owned(),
            },
        ),
        (
            "a runtime package twice",
            package("\"libfoo\", \"libfoo\""),
            HomebrewError::DuplicateLinuxPackage {
                formula: widget(),
                value: "libfoo".to_owned(),
            },
        ),
        (
            "thirty-three runtime packages",
            package(&many),
            HomebrewError::TooManyLinuxPackages { formula: widget() },
        ),
        (
            "a binary with a space",
            keys("bin = \"bad bin\"\n"),
            HomebrewError::InvalidBin {
                formula: widget(),
                bin: "bad bin".to_owned(),
            },
        ),
        (
            "a manifest with a query",
            keys(&format!("manifest = \"{query}\"\n")),
            manifest(query),
        ),
        (
            "a manifest above the root",
            keys("manifest = \"../Cargo.toml\"\n"),
            manifest("../Cargo.toml"),
        ),
        (
            "a manifest of another name",
            keys("manifest = \"w/Other.toml\"\n"),
            manifest("w/Other.toml"),
        ),
        (
            "an absolute manifest",
            keys("manifest = \"/abs/Cargo.toml\"\n"),
            manifest("/abs/Cargo.toml"),
        ),
        (
            "an upper-case dependency",
            keys("depends_on = [\"Foo\"]\n"),
            HomebrewError::InvalidDependency {
                formula: widget(),
                dependency: "Foo".to_owned(),
            },
        ),
        (
            "a test argument with a space",
            with_test("args = [\"a b\"]\nexpect = \"ok\"\n"),
            HomebrewError::InvalidTestArgument {
                formula: widget(),
                value: "a b".to_owned(),
            },
        ),
        (
            "an empty test expectation",
            with_test("args = []\nexpect = \"\"\n"),
            HomebrewError::InvalidTestExpectation { formula: widget() },
        ),
        (
            "a control character in the expectation",
            with_test("args = []\nexpect = \"a\\u0007b\"\n"),
            HomebrewError::InvalidTestExpectation { formula: widget() },
        ),
    ]
}

#[test]
fn every_refusal_names_its_variant_and_the_offending_value() {
    let table = [
        identity_refusals(),
        tag_refusals(),
        platform_refusals(),
        key_refusals(),
    ]
    .concat();
    for (label, text, expected) in table {
        assert_eq!(parse_config(&text), Err(expected), "{label}");
    }
}

#[test]
fn text_that_is_not_a_schema_one_table_is_invalid_toml() {
    let unknown_test = with_test("args = []\nexpect = \"ok\"\nextra = 1\n");
    let cases = [
        ("a removed key", keys("dispatch_checks = true\n")),
        ("an unknown top-level key", format!("{HEADER}extra = 1\n")),
        ("an unknown test key", unknown_test),
        ("a missing schema", keys("").replace("schema = 1\n", "")),
        (
            "a missing platforms table",
            format!("{HEADER}\n[[formula]]\n{IDENTITY}"),
        ),
        (
            "a missing name",
            keys("").replace("name = \"widget\"\n", ""),
        ),
        ("not toml", "schema = = 1".to_owned()),
    ];
    for (label, text) in cases {
        assert!(
            matches!(parse_config(&text), Err(HomebrewError::InvalidToml { .. })),
            "{label}"
        );
    }
}
