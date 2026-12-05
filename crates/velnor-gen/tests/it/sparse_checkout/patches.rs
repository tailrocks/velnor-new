// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::*;
use velnor_model::{PackageDependency, PackageName};

#[test]
fn a_lane_keeps_a_local_patch_reached_through_a_registry_dependency() -> TestResult {
    let mut app = lib("app", "a/app/Cargo.toml")?;
    app.dependencies.push(PackageDependency {
        name: PackageName::new("wrapper")?,
        kind: DependencyKind::Normal,
        platform: None,
        optional: false,
        manifest: None,
        features: Vec::new(),
        rename: None,
    });
    let text = workflow(&repo(
        vec![
            ("a/Cargo.toml", vec![app]),
            ("b/Cargo.toml", vec![lib("base", "b/base/Cargo.toml")?]),
        ],
        &[
            ("mise.toml", WITH_RUST),
            (".velnor/rust-ci.toml", ON),
            (
                "a/Cargo.toml",
                "[workspace]\n\n[patch.crates-io]\npatched = { path = \"../vendor/patched\" }\n",
            ),
            (
                "vendor/patched/Cargo.toml",
                "[package]\nname = \"patched\"\n",
            ),
        ],
    )?)?;
    let jobs = jobs_of(&text);
    let lane = |name: &str| {
        jobs.iter()
            .find(|(id, _)| id == name)
            .map(|(_, block)| block.as_str())
    };
    let a = lane("rust-a").ok_or("missing patch consumer lane")?;
    let b = lane("rust-b").ok_or("missing unrelated lane")?;
    assert!(a.contains("sparse-checkout: |"), "{a}");
    assert!(lane_listing(a).contains(&"/vendor/patched/"), "{a}");
    assert!(lane_listing(b).contains(&"/b/"), "{b}");
    assert!(!lane_listing(b).contains(&"/vendor/patched/"), "{b}");
    Ok(())
}

#[test]
fn an_ambiguous_inline_module_path_cannot_be_omitted_from_sparse_checkout() -> TestResult {
    let mut app = lib("app", "a/app/Cargo.toml")?;
    app.dependencies.push(PackageDependency {
        name: PackageName::new("wrapper")?,
        kind: DependencyKind::Normal,
        platform: None,
        optional: false,
        manifest: None,
        features: Vec::new(),
        rename: None,
    });
    let make = |source| {
        workflow(&repo(
            vec![
                ("a/Cargo.toml", vec![app.clone()]),
                ("b/Cargo.toml", vec![lib("base", "b/base/Cargo.toml")?]),
            ],
            &[
                ("mise.toml", WITH_RUST),
                (".velnor/rust-ci.toml", ON),
                (
                    "a/Cargo.toml",
                    "[workspace]\n\n[patch.crates-io]\npatched = { path = \"../vendor/patched\" }\n",
                ),
                (
                    "vendor/patched/Cargo.toml",
                    "[package]\nname = \"patched\"\n",
                ),
                ("vendor/patched/src/lib.rs", source),
                ("vendor/patched/src/inline/anchor.txt", ""),
                ("vendor/data/shared.rs", ""),
                ("data/shared.rs", ""),
            ],
        )?)
    };
    let bounded = make("#[path = \"../../../data/shared.rs\"] mod shared;")?;
    let bounded_jobs = jobs_of(&bounded);
    let bounded_lane = bounded_jobs
        .iter()
        .find(|(id, _)| id == "rust-a")
        .ok_or("missing bounded lane")?
        .1
        .as_str();
    assert!(
        bounded_lane.contains("sparse-checkout: |"),
        "{bounded_lane}"
    );
    assert!(
        lane_listing(bounded_lane).contains(&"/data/shared.rs"),
        "{bounded_lane}"
    );
    let text = make("mod inline { #[path = \"../../../data/shared.rs\"] mod shared; }")?;
    let jobs = jobs_of(&text);
    let lane = jobs
        .iter()
        .find(|(id, _)| id == "rust-a")
        .ok_or("missing lane")?
        .1
        .as_str();
    assert!(
        !lane.contains("sparse-checkout: |")
            || lane_listing(lane).contains(&"/vendor/data/shared.rs"),
        "{lane}"
    );
    let unrelated = jobs
        .iter()
        .find(|(id, _)| id == "rust-b")
        .ok_or("missing unrelated lane")?
        .1
        .as_str();
    assert!(unrelated.contains("sparse-checkout: |"), "{unrelated}");
    Ok(())
}

#[test]
fn non_rs_patch_target_reads_are_kept_in_the_consumer_lane() -> TestResult {
    let mut app = lib("app", "a/app/Cargo.toml")?;
    app.dependencies.push(PackageDependency {
        name: PackageName::new("wrapper")?,
        kind: DependencyKind::Normal,
        platform: None,
        optional: false,
        manifest: None,
        features: Vec::new(),
        rename: None,
    });
    let make = |source| {
        workflow(&repo(
            vec![
                ("a/Cargo.toml", vec![app.clone()]),
                ("b/Cargo.toml", vec![lib("base", "b/base/Cargo.toml")?]),
            ],
            &[
                ("mise.toml", WITH_RUST),
                (".velnor/rust-ci.toml", ON),
                (
                    "a/Cargo.toml",
                    "[workspace]\n[patch.crates-io]\npatched = { path = \"../vendor/patched\" }\n",
                ),
                (
                    "vendor/patched/Cargo.toml",
                    "[package]\nname = \"patched\"\n[lib]\npath = \"src/entry.txt\"\n",
                ),
                ("vendor/patched/src/entry.txt", source),
                ("shared.txt", "data"),
            ],
        )?)
    };
    for (source, bounded) in [
        (
            "const DATA: &str = include_str!(\"../../../shared.txt\");",
            true,
        ),
        (
            "const DATA: &str = include_str!(concat!(\"../../../\", \"shared.txt\"));",
            false,
        ),
    ] {
        let text = make(source)?;
        let jobs = jobs_of(&text);
        let a = jobs
            .iter()
            .find(|(id, _)| id == "rust-a")
            .ok_or("missing consumer")?
            .1
            .as_str();
        let b = jobs
            .iter()
            .find(|(id, _)| id == "rust-b")
            .ok_or("missing unrelated")?
            .1
            .as_str();
        assert_eq!(a.contains("sparse-checkout: |"), bounded, "{a}");
        if bounded {
            assert!(lane_listing(a).contains(&"/shared.txt"), "{a}");
            assert!(lane_listing(a).contains(&"/vendor/patched/"), "{a}");
        }
        assert!(b.contains("sparse-checkout: |"), "{b}");
        assert!(!lane_listing(b).contains(&"/shared.txt"), "{b}");
    }
    Ok(())
}
