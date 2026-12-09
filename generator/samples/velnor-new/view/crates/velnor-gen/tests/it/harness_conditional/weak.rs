// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

fn weak_forward_view(
    conditional: bool,
    defaults: &[&str],
    required_feature: &str,
) -> Result<RepoView, Box<dyn std::error::Error>> {
    let manifest_a = format!(
        "[package]\nname = \"a\"\n[features]\nx = []\ny = []\n[[test]]\nname = \"gated\"\nharness = false\nrequired-features = [{required_feature:?}]\n"
    );
    let defaults = defaults
        .iter()
        .map(|feature| format!("{feature:?}"))
        .collect::<Vec<_>>()
        .join(", ");
    let dependencies = if conditional {
        "[target.'cfg(unix)'.dependencies]"
    } else {
        "[dependencies]"
    };
    let manifest_b = format!(
        "[package]\nname = \"b\"\n[features]\ndefault = [{defaults}]\n{dependencies}\na = {{ path = \"../a\", optional = true }}\n"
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
        &[("a", DependencyKind::Normal, "a/Cargo.toml")],
        &[("b", TargetKind::Lib, true)],
    )?;
    b.dependencies[0].optional = true;
    b.dependencies[0].platform = conditional.then(|| "cfg(unix)".to_owned());
    view(
        &[
            ("Cargo.toml", WORKSPACE),
            ("a/Cargo.toml", &manifest_a),
            ("b/Cargo.toml", &manifest_b),
        ],
        vec![a, b],
    )
}

#[test]
fn a_conditional_weak_forward_requires_optional_dependency_activation() -> TestResult {
    for (defaults, required_feature, active) in [
        (&["a?/x"][..], "x", false),
        (&["a", "a?/x"][..], "x", true),
        (&["dep:a", "a?/x"][..], "x", true),
        (&["a/x", "a?/y"][..], "y", true),
    ] {
        let v = weak_forward_view(true, defaults, required_feature)?;
        if active {
            assert_conditional_refusal(&v)?;
        } else {
            let text = workflow(&v)?;
            assert!(!text.contains("--test=gated"), "{text}");
        }
    }
    Ok(())
}

#[test]
fn an_unconditional_weak_forward_requires_optional_dependency_activation() -> TestResult {
    for (defaults, required_feature, active) in [
        (&["a?/x"][..], "x", false),
        (&["a", "a?/x"][..], "x", true),
        (&["dep:a", "a?/x"][..], "x", true),
        (&["a/x", "a?/y"][..], "y", true),
    ] {
        let v = weak_forward_view(false, defaults, required_feature)?;
        let text = workflow(&v)?;
        assert_eq!(text.contains("--test=gated"), active, "{text}");
    }
    Ok(())
}
