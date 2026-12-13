// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_release::{ContentProblem, HomebrewError, MacosVersion, PlatformProblem, parse_config};

use super::refusals::{Refusal, identity_refusals, tag_refusals};
use super::{
    ARM, HEADER, IDENTITY, INTEL, LINUX, content, document, keys, platform, platforms, with_test,
};

fn asset(value: &str) -> HomebrewError {
    platform(PlatformProblem::InvalidAsset {
        platform: "linux-x64".to_owned(),
        asset: value.to_owned(),
    })
}

fn manifest(value: &str) -> HomebrewError {
    content(ContentProblem::InvalidManifest {
        path: value.to_owned(),
    })
}

fn below(value: &str, major: u16, minor: u8) -> HomebrewError {
    platform(PlatformProblem::DeploymentTargetBelowMinimum {
        value: value.to_owned(),
        minimum: MacosVersion { major, minor },
    })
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
            platform(PlatformProblem::Unknown {
                platform: "linux-riscv".to_owned(),
            }),
        ),
        (
            "no platforms",
            platforms(""),
            platform(PlatformProblem::NoneNamed),
        ),
        (
            "no linux-x64",
            platforms(ARM),
            platform(PlatformProblem::MissingLinuxX64),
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
            platform(PlatformProblem::DuplicateAsset {
                asset: "widget-x86_64-unknown-linux-musl.tar.gz".to_owned(),
            }),
        ),
        (
            "a deployment target without a minor",
            target("11", &both),
            platform(PlatformProblem::InvalidDeploymentTarget {
                value: "11".to_owned(),
            }),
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
            platform(PlatformProblem::DeploymentTargetNeedsMacos),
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
            content(ContentProblem::InvalidLinuxPackage {
                value: "Libfoo".to_owned(),
            }),
        ),
        (
            "a runtime package twice",
            package("\"libfoo\", \"libfoo\""),
            content(ContentProblem::DuplicateLinuxPackage {
                value: "libfoo".to_owned(),
            }),
        ),
        (
            "thirty-three runtime packages",
            package(&many),
            content(ContentProblem::TooManyLinuxPackages),
        ),
        (
            "a binary with a space",
            keys("bin = \"bad bin\"\n"),
            content(ContentProblem::InvalidBin {
                bin: "bad bin".to_owned(),
            }),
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
            content(ContentProblem::InvalidDependency {
                dependency: "Foo".to_owned(),
            }),
        ),
        (
            "a test argument with a space",
            with_test("args = [\"a b\"]\nexpect = \"ok\"\n"),
            content(ContentProblem::InvalidTestArgument {
                value: "a b".to_owned(),
            }),
        ),
        (
            "an empty test expectation",
            with_test("args = []\nexpect = \"\"\n"),
            content(ContentProblem::InvalidTestExpectation),
        ),
        (
            "a control character in the expectation",
            with_test("args = []\nexpect = \"a\\u0007b\"\n"),
            content(ContentProblem::InvalidTestExpectation),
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
fn linux_package_names_outside_the_allowed_shape_have_the_exact_refusal_message() {
    for value in ["Libfoo", "-libfoo", "lib foo", "lib;foo"] {
        let error = parse_config(&keys(&format!("linux_packages = [{value:?}]\n")))
            .expect_err("invalid package name must be refused");
        assert_eq!(
            error.to_string(),
            format!(
                ".velnor/homebrew.toml: formula widget has linux_packages entry {value:?}, which is not an Ubuntu package name"
            ),
            "{value:?}"
        );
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
