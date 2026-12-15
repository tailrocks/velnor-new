// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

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
    let a = package("a", "a/Cargo.toml", &[], &[("gated", TargetKind::Test, true)])?;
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
    let a = package("a", "a/Cargo.toml", &[], &[("gated", TargetKind::Test, true)])?;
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
