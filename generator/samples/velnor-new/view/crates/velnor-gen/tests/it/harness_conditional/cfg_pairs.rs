// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt::Write;

fn many_cfg_pairs_view(relevant: bool) -> Result<RepoView, Box<dyn std::error::Error>> {
    let forwarded = if relevant { "x" } else { "y" };
    let manifest_a = "[package]\nname = \"a\"\n[features]\nx = []\ny = []\n[[test]]\nname = \"gated\"\nharness = false\nrequired-features = [\"x\"]\n";
    let mut features = format!("default = [\"a/{forwarded}\"]\n");
    let mut targets = "[target.'cfg(unix)'.dependencies]\na = { path = \"../a\" }\n".to_owned();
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
    b.dependencies[0].platform = Some("cfg(unix)".to_owned());
    let base = b.dependencies[0].clone();
    for index in 0..20 {
        for negated in [false, true] {
            let alias = format!("noise_{index}_{negated}");
            let cfg = if negated {
                format!("cfg(not(target_feature = \"f{index}\"))")
            } else {
                format!("cfg(target_feature = \"f{index}\")")
            };
            if relevant {
                writeln!(features, "dormant_{index}_{negated} = [\"{alias}/x\"]")?;
            }
            write!(
                targets,
                "[target.'{cfg}'.dependencies]\n{alias} = {{ package = \"a\", path = \"../a\" }}\n"
            )?;
            let mut dependency = base.clone();
            dependency.rename = Some(alias);
            dependency.platform = Some(cfg);
            b.dependencies.push(dependency);
        }
    }
    let manifest_b = format!("[package]\nname = \"b\"\n[features]\n{features}{targets}");
    view(
        &[
            ("Cargo.toml", WORKSPACE),
            ("a/Cargo.toml", manifest_a),
            ("b/Cargo.toml", &manifest_b),
        ],
        vec![a, b],
    )
}

#[test]
fn an_immediate_refusal_short_circuits_many_relevant_cfg_pairs() -> TestResult {
    let v = many_cfg_pairs_view(true)?;
    assert_conditional_refusal(&v)
}

#[test]
fn unrelated_cfg_pairs_do_not_delay_a_no_match_analysis() -> TestResult {
    let v = many_cfg_pairs_view(false)?;
    let text = workflow(&v)?;
    assert!(!text.contains("--test=gated"), "{text}");
    Ok(())
}
