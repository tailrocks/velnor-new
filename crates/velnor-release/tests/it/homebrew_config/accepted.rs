// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_release::{Channel, FormulaConfig, ReleaseTarget, TagForm, parse_config};

use super::{
    ARM, IDENTITY, INTEL, LINUX, document, first, formula, keys, platforms, tweaked, with_test,
};
use crate::fixture::TestResult;

type Check = fn(&FormulaConfig) -> bool;

fn case(label: &'static str, text: String, check: Check) -> (&'static str, String, Check) {
    (label, text, check)
}

fn accepted_identities() -> Vec<(&'static str, String, Check)> {
    vec![
        case(
            "bare tag",
            tweaked("v{{ version }}", "{{ version }}"),
            |f| f.tag == TagForm::Bare,
        ),
        case(
            "prefixed tag",
            tweaked("v{{ version }}", "tools-v{{ version }}"),
            |f| {
                f.tag
                    == TagForm::Prefixed {
                        prefix: "tools-".to_owned(),
                    }
            },
        ),
        case(
            "preview tag on the preview channel",
            keys("channel = \"preview\"\n").replace("v{{ version }}", "preview-{{ commit }}"),
            |f| f.tag == TagForm::Preview && f.channel == Channel::Preview,
        ),
        case(
            "a dash before a digit in the name",
            tweaked("\"widget\"", "\"foo-2bar\""),
            |f| f.name.as_str() == "foo-2bar",
        ),
        case(
            "a formula named tap",
            tweaked("\"widget\"", "\"tap\""),
            |f| f.name.as_str() == "tap",
        ),
    ]
}

fn accepted_keys() -> Vec<(&'static str, String, Check)> {
    let many = (0..32)
        .map(|index| format!("\"lib{index}\""))
        .collect::<Vec<_>>()
        .join(", ");
    vec![
        case(
            "a versioned dependency",
            keys("depends_on = [\"openssl@3\"]\n"),
            |f| f.depends_on == ["openssl@3"],
        ),
        case(
            "ubuntu runtime packages",
            keys("linux_packages = [\"libsecret-1-0\", \"g++\"]\n"),
            |f| f.linux_packages == ["libsecret-1-0", "g++"],
        ),
        case(
            "thirty-two runtime packages",
            keys(&format!("linux_packages = [{many}]\n")),
            |f| f.linux_packages.len() == 32,
        ),
        case(
            "a manifest in a subdirectory",
            keys("manifest = \"crates/widget/Cargo.toml\"\n"),
            |f| f.manifest == "crates/widget/Cargo.toml",
        ),
        case(
            "an expectation with spaces and a heading",
            with_test("args = [\"template\", \"Bug\"]\nexpect = \"## What happens\"\n"),
            |f| {
                f.test
                    .as_ref()
                    .is_some_and(|t| t.expect == "## What happens")
            },
        ),
    ]
}

fn accepted_platforms() -> Vec<(&'static str, String, Check)> {
    vec![
        case(
            "an Intel-only formula at the lowest deployment target",
            document(
                "macos_deployment_target = \"10.12\"\n",
                &format!("{LINUX}{INTEL}"),
            ),
            |f| f.macos_deployment_target == "10.12",
        ),
        case(
            "an arm64 formula at its own minimum",
            document(
                "macos_deployment_target = \"11.0\"\n",
                &format!("{LINUX}{ARM}"),
            ),
            |f| f.macos_deployment_target == "11.0",
        ),
        case(
            "a versioned asset template",
            platforms("linux-x64 = \"{{ version }}-widget.tar.gz\"\n"),
            |f| {
                f.assets.get(&ReleaseTarget::LinuxX64).map(String::as_str)
                    == Some("{{ version }}-widget.tar.gz")
            },
        ),
    ]
}

#[test]
fn every_accepted_shape_of_a_formula_is_accepted() -> TestResult {
    let cases = [accepted_identities(), accepted_keys(), accepted_platforms()].concat();
    for (label, text, check) in cases {
        let config = parse_config(&text).map_err(|error| format!("{label}: {error}"))?;
        assert!(check(first(&config)?), "{label}");
    }
    Ok(())
}

#[test]
fn several_formulas_are_kept_in_file_order() -> TestResult {
    let gadget = formula(&IDENTITY.replace("widget", "gadget"), "", LINUX);
    let config = parse_config(&format!("{}\n{gadget}", keys("")))?;
    let names: Vec<&str> = config.formulas.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["widget", "gadget"]);
    Ok(())
}
