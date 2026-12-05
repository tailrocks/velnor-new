// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use velnor_gen::io::{read_checkout, record_sample};
use velnor_model::RepoPath;

use crate::io::Repo;

#[path = "../../../velnor-gen/tests/it/golden_sample.rs"]
mod golden_sample;

pub(crate) fn lane<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let start = text.find(&format!("\n  {name}:\n"))?;
    let rest = &text[start + 1..];
    let end = rest
        .lines()
        .skip(1)
        .scan(rest.lines().next()?.len() + 1, |offset, line| {
            let current = *offset;
            *offset += line.len() + 1;
            Some((current, line))
        })
        .find(|(_, line)| line.starts_with("  ") && !line.starts_with("   ") && line.ends_with(':'))
        .map_or(rest.len(), |(offset, _)| offset);
    Some(&rest[..end])
}

#[test]
fn recorded_sample_preserves_non_rs_patch_target_and_its_bounded_read() -> Result<(), Box<dyn Error>>
{
    let source = Repo::new("sample-patch-source");
    let destination = Repo::new("sample-patch-destination");
    source.write_all(&[
        ("mise.toml", include_str!("../../../../generator/samples/feature-lane/view/mise.toml")),
        ("mise.lock", include_str!("../../../../generator/samples/feature-lane/view/mise.lock")),
        (".velnor/rust-ci.toml", "full_run = \"off\"\nsparse_checkout = true\nexclude = [\"vendor/patched/Cargo.toml\"]\n"),
        (".velnor/rust-ci.lock", include_str!("../../../../.velnor/rust-ci.lock")),
        ("a/Cargo.toml", "[workspace]\nmembers = [\"app\"]\nresolver = \"3\"\n[patch.crates-io]\npatched = { path = \"../vendor/patched\" }\n"),
        ("a/Cargo.lock", "version = 4\n"),
        ("a/app/Cargo.toml", "[package]\nname = \"app\"\nversion = \"1.0.0\"\nedition = \"2024\"\n"),
        ("a/app/src/lib.rs", ""),
        ("b/Cargo.toml", "[package]\nname = \"base\"\nversion = \"1.0.0\"\nedition = \"2024\"\n"),
        ("b/Cargo.lock", "version = 4\n"),
        ("b/src/lib.rs", ""),
        ("vendor/patched/Cargo.toml", "[package]\nname = \"patched\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[lib]\npath = \"src/entry.txt\"\n"),
        ("vendor/patched/src/entry.txt", "const DATA: &str = include_str!(\"../../../shared.txt\");"),
        ("shared.txt", "data"),
    ]);
    let live = read_checkout(source.root())?.view;
    record_sample(destination.root(), source.root(), "demo")?;
    let replay = golden_sample::load(&destination.root().join("generator/samples/demo"))?;
    for view in [&live, &replay] {
        let (files, _) = velnor_gen::expected_with_notes(view)?;
        let text = files
            .get(&RepoPath::new(".github/workflows/ci.yml")?)
            .ok_or("missing workflow")?;
        let a = lane(text, "rust-a").ok_or("missing consumer lane")?;
        let b = lane(text, "rust-b").ok_or("missing unrelated lane")?;
        assert!(
            a.contains("sparse-checkout: |")
                && a.contains("/vendor/patched/")
                && a.contains("/shared.txt"),
            "{a}"
        );
        assert!(
            b.contains("sparse-checkout: |")
                && !b.contains("/vendor/patched/")
                && !b.contains("/shared.txt"),
            "{b}"
        );
    }
    Ok(())
}

#[test]
fn recorded_sample_preserves_plain_patch_sources_and_selection() -> Result<(), Box<dyn Error>> {
    let source = Repo::new("sample-plain-patch-source");
    let destination = Repo::new("sample-plain-patch-destination");
    source.write_all(&[
        ("mise.toml", include_str!("../../../../generator/samples/feature-lane/view/mise.toml")),
        ("mise.lock", include_str!("../../../../generator/samples/feature-lane/view/mise.lock")),
        (".velnor/rust-ci.toml", "full_run = \"off\"\nsparse_checkout = true\nexclude = [\"vendor/patched/Cargo.toml\"]\n"),
        (".velnor/rust-ci.lock", include_str!("../../../../.velnor/rust-ci.lock")),
        ("a/Cargo.toml", "[workspace]\nmembers = [\"app\"]\nresolver = \"3\"\n[patch.crates-io]\npatched = { path = \"../vendor/patched\" }\n"),
        ("a/Cargo.lock", "version = 4\n"),
        ("a/app/Cargo.toml", "[package]\nname = \"app\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[dependencies]\npatched = \"1.0\"\n"),
        ("a/app/src/lib.rs", ""),
        ("b/Cargo.toml", "[package]\nname = \"base\"\nversion = \"1.0.0\"\nedition = \"2024\"\n"),
        ("b/Cargo.lock", "version = 4\n"), ("b/src/lib.rs", ""),
        ("vendor/patched/Cargo.toml", "[package]\nname = \"patched\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[lib]\npath = \"src/custom.rs\"\n"),
        ("vendor/patched/src/custom.rs", "pub fn patched() {}"),
        ("vendor/patched/src/module.rs", "pub fn module() {}"),
    ]);
    let live = read_checkout(source.root())?.view;
    record_sample(destination.root(), source.root(), "plain")?;
    let replay = golden_sample::load(&destination.root().join("generator/samples/plain"))?;
    for view in [&live, &replay] {
        let (files, _) = velnor_gen::expected_with_notes(view)?;
        let text = files
            .get(&RepoPath::new(".github/workflows/ci.yml")?)
            .ok_or("missing workflow")?;
        assert!(
            lane(text, "rust-a")
                .ok_or("missing a")?
                .contains("sparse-checkout: |")
        );
        assert!(
            lane(text, "rust-b")
                .ok_or("missing b")?
                .contains("sparse-checkout: |")
        );
        let facts = velnor_rust::detect(view)?;
        for (changed, selected, omitted) in [
            (
                "vendor/patched/src/custom.rs",
                "a/Cargo.toml",
                "b/Cargo.toml",
            ),
            ("b/src/lib.rs", "b/Cargo.toml", "a/Cargo.toml"),
        ] {
            let changes = velnor_model::ChangeSet {
                paths: [RepoPath::new(changed)?].into_iter().collect(),
                ..Default::default()
            };
            let result = velnor_rust::select(&facts, &changes);
            assert!(
                !matches!(
                    result.get(&RepoPath::new(selected)?),
                    Some(velnor_model::RustSelection::None) | None
                ),
                "{result:?}"
            );
            assert!(
                matches!(
                    result.get(&RepoPath::new(omitted)?),
                    Some(velnor_model::RustSelection::None)
                ),
                "{result:?}"
            );
        }
    }
    Ok(())
}

#[test]
fn recorded_sample_omits_plain_owned_sources_without_changing_the_plan()
-> Result<(), Box<dyn Error>> {
    let source = Repo::new("sample-plain-owned-source");
    let destination = Repo::new("sample-plain-owned-destination");
    source.write_all(&[
        (
            "mise.toml",
            include_str!("../../../../generator/samples/feature-lane/view/mise.toml"),
        ),
        (
            "mise.lock",
            include_str!("../../../../generator/samples/feature-lane/view/mise.lock"),
        ),
        (
            ".velnor/rust-ci.toml",
            "full_run = \"off\"\nsparse_checkout = true\n",
        ),
        (
            ".velnor/rust-ci.lock",
            include_str!("../../../../.velnor/rust-ci.lock"),
        ),
        (
            "a/Cargo.toml",
            "[package]\nname = \"a\"\nversion = \"1.0.0\"\nedition = \"2024\"\n",
        ),
        ("a/Cargo.lock", "version = 4\n"),
        ("a/src/lib.rs", "pub fn a() {}"),
        (
            "b/Cargo.toml",
            "[package]\nname = \"b\"\nversion = \"1.0.0\"\nedition = \"2024\"\n",
        ),
        ("b/Cargo.lock", "version = 4\n"),
        ("b/src/lib.rs", "pub fn b() {}"),
    ]);
    let live = read_checkout(source.root())?.view;
    record_sample(destination.root(), source.root(), "owned")?;
    let sample = destination.root().join("generator/samples/owned");
    assert!(!sample.join("view/a/src/lib.rs").exists());
    let replay = golden_sample::load(&sample)?;
    let changes = velnor_model::ChangeSet {
        paths: [RepoPath::new("a/src/lib.rs")?].into_iter().collect(),
        ..Default::default()
    };
    let live_facts = velnor_rust::detect(&live)?;
    let replay_facts = velnor_rust::detect(&replay)?;
    assert_eq!(
        velnor_rust::select(&live_facts, &changes),
        velnor_rust::select(&replay_facts, &changes)
    );
    for view in [&live, &replay] {
        let (files, _) = velnor_gen::expected_with_notes(view)?;
        let text = files
            .get(&RepoPath::new(".github/workflows/ci.yml")?)
            .ok_or("missing workflow")?;
        assert!(
            lane(text, "rust-a")
                .ok_or("missing a")?
                .contains("sparse-checkout: |")
        );
        assert!(
            lane(text, "rust-b")
                .ok_or("missing b")?
                .contains("sparse-checkout: |")
        );
    }
    Ok(())
}
