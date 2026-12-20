// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{DependencyKind, RepoPath, RepoView, TargetKind};
use velnor_rust::{CONFIG_PATH, DetectError, Reason, detect};

use crate::facts::{TestResult, package, repo};
use crate::pipeline::workflow;

const NEXTEST_MISE: &str = "[wrappers.cargo]\ncommand = \"mbx\"\nenv = { MBX_CARGO_SHIM_MODE = \"1\" }\n\n[tools]\nrust = { version = \"1.99.1\", mr_boxington = true }\nmr-boxington = \"v1.30.0\"\n\"aqua:nextest-rs/nextest/cargo-nextest\" = \"0.9.151\"\n";
const WORKSPACE: &str = "[workspace]\nmembers = [\"a\", \"b\"]\nresolver = \"2\"\n";

fn view(
    manifests: &[(&str, &str)],
    packages: Vec<velnor_model::RustPackage>,
) -> Result<RepoView, Box<dyn std::error::Error>> {
    let mut files = vec![("mise.toml", NEXTEST_MISE)];
    files.extend_from_slice(manifests);
    repo(vec![("Cargo.toml", packages)], &files)
}

fn assert_conditional_refusal(view: &RepoView) -> TestResult {
    let Err(error) = detect(view) else {
        return Err("conditional feature forwarding must be refused".into());
    };
    match error {
        DetectError::Invalid {
            path,
            reason: Reason::FeatureForwardedThroughTargetTable { .. },
        } => assert_eq!(path, RepoPath::new("a/Cargo.toml")?),
        error => return Err(format!("unexpected detection result: {error:?}").into()),
    }
    Ok(())
}

include!("harness_conditional/cfg_pairs.rs");
include!("harness_conditional/weak.rs");

#[test]
fn the_per_package_steps_and_the_archive_build_follow_the_packages_the_plan_selected() -> TestResult
{
    let manifest = "[package]\nname = \"a\"\n[[test]]\nname = \"custom\"\nharness = false\n";
    let a = package(
        "a",
        "a/Cargo.toml",
        &[],
        &[
            ("a", TargetKind::Lib, true),
            ("custom", TargetKind::Test, true),
        ],
    )?;
    let b = package("b", "b/Cargo.toml", &[], &[("b", TargetKind::Lib, true)])?;
    let config = "shape = \"groups\"\n";
    let text = workflow(&repo(
        vec![("Cargo.toml", vec![a, b])],
        &[
            ("mise.toml", NEXTEST_MISE),
            ("a/Cargo.toml", manifest),
            (CONFIG_PATH.as_str(), config),
        ],
    )?)?
    .replace("''", "'");
    let archive = text
        .lines()
        .find(|line| line.contains("nextest archive"))
        .unwrap_or_default();
    assert!(
        archive.contains("archive --workspace --locked") && !archive.contains("PACKAGE_ARGS"),
        "{archive}"
    );
    for (name, package) in [
        ("Test a custom", "a"),
        ("Check a alone", "a"),
        ("Check b alone", "b"),
    ] {
        let marker = format!("name: {name}\n");
        let block: String = text
            .lines()
            .skip_while(|line| !line.ends_with(marker.trim_end()))
            .take_while(|line| !line.contains("run: "))
            .collect::<Vec<_>>()
            .join("\n");
        let selected = format!(
            "contains(format(' {{0}} ', (steps.replan.outputs.rust_root_package_args || needs.rust-plan.outputs.rust_root_package_args)), ' -p {package} ')"
        );
        assert!(block.contains(&selected), "{name}: {block}");
        assert!(block.contains("' --workspace '"), "{name}: {block}");
    }
    Ok(())
}

#[test]
fn conditional_forward_to_transitive_feature_on_gated_harness_is_rejected() -> TestResult {
    let manifest_a = "[package]\nname = \"a\"\n[features]\nx = [\"y\"]\ny = []\n[[test]]\nname = \"gated\"\nharness = false\nrequired-features = [\"y\"]\n";
    let manifest_b = "[package]\nname = \"b\"\n[features]\ndefault = [\"a/x\"]\n[target.'cfg(unix)'.dependencies]\na = { path = \"../a\" }\n";
    let a = package(
        "a",
        "a/Cargo.toml",
        &[],
        &[("gated", TargetKind::Test, true)],
    )?;
    let b = package(
        "b",
        "b/Cargo.toml",
        &[("a", DependencyKind::Normal, "a/Cargo.toml")],
        &[("b", TargetKind::Lib, true)],
    )?;
    let v = view(
        &[
            ("Cargo.toml", WORKSPACE),
            ("a/Cargo.toml", manifest_a),
            ("b/Cargo.toml", manifest_b),
        ],
        vec![a, b],
    )?;
    assert!(workflow(&v).is_err());
    Ok(())
}

#[test]
fn conditional_forward_for_unconditionally_enabled_harness_feature_is_allowed() -> TestResult {
    let manifest_a = "[package]\nname = \"a\"\n[features]\ndefault = [\"x\"]\nx = []\n[[test]]\nname = \"gated\"\nharness = false\nrequired-features = [\"x\"]\n";
    let manifest_b = "[package]\nname = \"b\"\n[features]\ndefault = [\"a/x\"]\n[target.'cfg(unix)'.dependencies]\na = { path = \"../a\" }\n";
    let a = package(
        "a",
        "a/Cargo.toml",
        &[],
        &[("gated", TargetKind::Test, true)],
    )?;
    let b = package(
        "b",
        "b/Cargo.toml",
        &[("a", DependencyKind::Normal, "a/Cargo.toml")],
        &[("b", TargetKind::Lib, true)],
    )?;
    let v = view(
        &[
            ("Cargo.toml", WORKSPACE),
            ("a/Cargo.toml", manifest_a),
            ("b/Cargo.toml", manifest_b),
        ],
        vec![a, b],
    )?;
    assert!(workflow(&v)?.contains("--test=gated"));
    Ok(())
}

#[test]
fn conditional_forward_for_non_test_target_harness_is_allowed() -> TestResult {
    let manifest_a = "[package]\nname = \"a\"\n[features]\nx = []\n[[bench]]\nname = \"gated\"\nharness = false\ntest = false\nrequired-features = [\"x\"]\n";
    let manifest_b = "[package]\nname = \"b\"\n[features]\ndefault = [\"a/x\"]\n[target.'cfg(unix)'.dependencies]\na = { path = \"../a\" }\n";
    let a = package(
        "a",
        "a/Cargo.toml",
        &[],
        &[("gated", TargetKind::Bench, false)],
    )?;
    let b = package(
        "b",
        "b/Cargo.toml",
        &[("a", DependencyKind::Normal, "a/Cargo.toml")],
        &[("b", TargetKind::Lib, true)],
    )?;
    let v = view(
        &[
            ("Cargo.toml", WORKSPACE),
            ("a/Cargo.toml", manifest_a),
            ("b/Cargo.toml", manifest_b),
        ],
        vec![a, b],
    )?;
    assert!(!workflow(&v)?.contains("--bench=gated"));
    Ok(())
}

#[test]
fn conditional_forward_to_partial_harness_requirements_is_allowed() -> TestResult {
    let manifest_a = "[package]\nname = \"a\"\n[features]\nx = []\ny = []\n[[test]]\nname = \"gated\"\nharness = false\nrequired-features = [\"x\", \"y\"]\n";
    let manifest_b = "[package]\nname = \"b\"\n[features]\ndefault = [\"a/x\"]\n[target.'cfg(unix)'.dependencies]\na = { path = \"../a\" }\n";
    let a = package(
        "a",
        "a/Cargo.toml",
        &[],
        &[("gated", TargetKind::Test, true)],
    )?;
    let b = package(
        "b",
        "b/Cargo.toml",
        &[("a", DependencyKind::Normal, "a/Cargo.toml")],
        &[("b", TargetKind::Lib, true)],
    )?;
    let v = view(
        &[
            ("Cargo.toml", WORKSPACE),
            ("a/Cargo.toml", manifest_a),
            ("b/Cargo.toml", manifest_b),
        ],
        vec![a, b],
    )?;
    assert!(!workflow(&v)?.contains("--test=gated"));
    Ok(())
}

#[test]
fn resolver_v1_unifies_target_table_forward_into_harness_invocation() -> TestResult {
    let workspace = "[workspace]\nmembers = [\"a\", \"b\"]\nresolver = \"1\"\n";
    let manifest_a = "[package]\nname = \"a\"\n[features]\nx = []\n[[test]]\nname = \"gated\"\nharness = false\nrequired-features = [\"x\"]\n";
    let manifest_b = "[package]\nname = \"b\"\n[features]\ndefault = [\"a/x\"]\n[target.'cfg(windows)'.dependencies]\na = { path = \"../a\" }\n";
    let a = package(
        "a",
        "a/Cargo.toml",
        &[],
        &[("gated", TargetKind::Test, true)],
    )?;
    let b = package(
        "b",
        "b/Cargo.toml",
        &[("a", DependencyKind::Normal, "a/Cargo.toml")],
        &[("b", TargetKind::Lib, true)],
    )?;
    let v = view(
        &[
            ("Cargo.toml", workspace),
            ("a/Cargo.toml", manifest_a),
            ("b/Cargo.toml", manifest_b),
        ],
        vec![a, b],
    )?;
    assert!(workflow(&v)?.contains("--test=gated"));
    Ok(())
}

#[test]
fn chained_conditional_forwards_to_gated_harness_are_rejected() -> TestResult {
    let workspace = "[workspace]\nmembers = [\"a\", \"b\", \"c\"]\nresolver = \"2\"\n";
    let manifest_a = "[package]\nname = \"a\"\n[features]\ny = []\n[[test]]\nname = \"gated\"\nharness = false\nrequired-features = [\"y\"]\n";
    let manifest_b = "[package]\nname = \"b\"\n[features]\ndefault = [\"c/x\"]\n[target.'cfg(unix)'.dependencies]\nc = { path = \"../c\" }\n";
    let manifest_c = "[package]\nname = \"c\"\n[features]\nx = [\"a/y\"]\n[target.'cfg(unix)'.dependencies]\na = { path = \"../a\" }\n";
    let a = package(
        "a",
        "a/Cargo.toml",
        &[],
        &[("gated", TargetKind::Test, true)],
    )?;
    let b = package(
        "b",
        "b/Cargo.toml",
        &[("c", DependencyKind::Normal, "c/Cargo.toml")],
        &[("b", TargetKind::Lib, true)],
    )?;
    let c = package(
        "c",
        "c/Cargo.toml",
        &[("a", DependencyKind::Normal, "a/Cargo.toml")],
        &[("c", TargetKind::Lib, true)],
    )?;
    let v = view(
        &[
            ("Cargo.toml", workspace),
            ("a/Cargo.toml", manifest_a),
            ("b/Cargo.toml", manifest_b),
            ("c/Cargo.toml", manifest_c),
        ],
        vec![a, b, c],
    )?;
    assert!(workflow(&v).is_err());
    Ok(())
}

#[test]
fn a_newly_reachable_forward_is_refused_only_when_its_cfg_is_compatible() -> TestResult {
    let workspace = "[workspace]\nmembers = [\"a\", \"b\", \"c\"]\nresolver = \"2\"\n";
    let manifest_a = "[package]\nname = \"a\"\n[features]\ny = []\n[[test]]\nname = \"gated\"\nharness = false\nrequired-features = [\"y\"]\n";
    let manifest_b = "[package]\nname = \"b\"\n[features]\ndefault = [\"c/x\"]\n[target.'cfg(unix)'.dependencies]\nc = { path = \"../c\" }\n";
    for target_os in ["linux", "windows"] {
        let cfg = format!("cfg(target_os = \"{target_os}\")");
        let manifest_c = format!(
            "[package]\nname = \"c\"\n[features]\nx = [\"a/y\"]\n[target.'{cfg}'.dependencies]\na = {{ path = \"../a\" }}\n"
        );
        let a = package(
            "a",
            "a/Cargo.toml",
            &[],
            &[("gated", TargetKind::Test, true)],
        )?;
        let mut b = package(
            "b",
            "b/Cargo.toml",
            &[("c", DependencyKind::Normal, "c/Cargo.toml")],
            &[("b", TargetKind::Lib, true)],
        )?;
        b.dependencies[0].platform = Some("cfg(unix)".to_owned());
        let mut c = package(
            "c",
            "c/Cargo.toml",
            &[("a", DependencyKind::Normal, "a/Cargo.toml")],
            &[("c", TargetKind::Lib, true)],
        )?;
        c.dependencies[0].platform = Some(cfg);
        let v = view(
            &[
                ("Cargo.toml", workspace),
                ("a/Cargo.toml", manifest_a),
                ("b/Cargo.toml", manifest_b),
                ("c/Cargo.toml", &manifest_c),
            ],
            vec![a, b, c],
        )?;
        if target_os == "linux" {
            assert_conditional_refusal(&v)?;
        } else {
            let text = workflow(&v)?;
            assert!(!text.contains("--test=gated"), "{text}");
        }
    }
    Ok(())
}

#[test]
fn mutually_exclusive_target_forwards_to_two_feature_harness_are_allowed() -> TestResult {
    let workspace = "[workspace]\nmembers = [\"a\", \"b\", \"c\"]\nresolver = \"2\"\n";
    let manifest_a = "[package]\nname = \"a\"\n[features]\nx = []\ny = []\n[[test]]\nname = \"gated\"\nharness = false\nrequired-features = [\"x\", \"y\"]\n";
    let manifest_b = "[package]\nname = \"b\"\n[features]\ndefault = [\"a/x\"]\n[target.'cfg(unix)'.dependencies]\na = { path = \"../a\" }\n";
    let manifest_c = "[package]\nname = \"c\"\n[features]\ndefault = [\"a/y\"]\n[target.'cfg(not(unix))'.dependencies]\na = { path = \"../a\" }\n";
    let a = package(
        "a",
        "a/Cargo.toml",
        &[],
        &[("gated", TargetKind::Test, true)],
    )?;
    let b = package(
        "b",
        "b/Cargo.toml",
        &[("a", DependencyKind::Normal, "a/Cargo.toml")],
        &[("b", TargetKind::Lib, true)],
    )?;
    let c = package(
        "c",
        "c/Cargo.toml",
        &[("a", DependencyKind::Normal, "a/Cargo.toml")],
        &[("c", TargetKind::Lib, true)],
    )?;
    let v = view(
        &[
            ("Cargo.toml", workspace),
            ("a/Cargo.toml", manifest_a),
            ("b/Cargo.toml", manifest_b),
            ("c/Cargo.toml", manifest_c),
        ],
        vec![a, b, c],
    )?;
    assert!(!workflow(&v)?.contains("--test=gated"));
    Ok(())
}

#[test]
fn unix_and_windows_forwards_to_a_two_feature_harness_are_allowed() -> TestResult {
    let workspace = "[workspace]\nmembers = [\"a\", \"b\", \"c\"]\nresolver = \"2\"\n";
    let manifest_a = "[package]\nname = \"a\"\n[features]\nx = []\ny = []\n[[test]]\nname = \"gated\"\nharness = false\nrequired-features = [\"x\", \"y\"]\n";
    let manifest_b = "[package]\nname = \"b\"\n[features]\ndefault = [\"a/x\"]\n[target.'cfg(unix)'.dependencies]\na = { path = \"../a\" }\n";
    let manifest_c = "[package]\nname = \"c\"\n[features]\ndefault = [\"a/y\"]\n[target.'cfg(windows)'.dependencies]\na = { path = \"../a\" }\n";
    let a = package(
        "a",
        "a/Cargo.toml",
        &[],
        &[("gated", TargetKind::Test, true)],
    )?;
    let b = package(
        "b",
        "b/Cargo.toml",
        &[("a", DependencyKind::Normal, "a/Cargo.toml")],
        &[("b", TargetKind::Lib, true)],
    )?;
    let c = package(
        "c",
        "c/Cargo.toml",
        &[("a", DependencyKind::Normal, "a/Cargo.toml")],
        &[("c", TargetKind::Lib, true)],
    )?;
    let v = view(
        &[
            ("Cargo.toml", workspace),
            ("a/Cargo.toml", manifest_a),
            ("b/Cargo.toml", manifest_b),
            ("c/Cargo.toml", manifest_c),
        ],
        vec![a, b, c],
    )?;
    assert!(!workflow(&v)?.contains("--test=gated"));
    Ok(())
}
