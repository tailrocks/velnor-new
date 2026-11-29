// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use velnor_gen::io::{read_checkout, record_sample};
use velnor_model::RepoPath;

use crate::io::Repo;

#[path = "../../../velnor-gen/tests/it/golden_sample.rs"]
mod golden_sample;

fn lane<'a>(text: &'a str, name: &str) -> Option<&'a str> {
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
