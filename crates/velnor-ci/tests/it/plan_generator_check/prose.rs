// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{FLAT, PINNED, merge, plan, world};

fn planned(name: &str, edit: impl FnOnce(&crate::io::Repo)) -> (String, String) {
    let repo = world(name, FLAT, PINNED);
    merge(&repo, edit);
    let (_, values) = plan(&repo);
    let value = |key: &str| values.get(key).cloned().unwrap_or_default();
    (value("rust_root_mode"), value("lint_generated_check"))
}

#[test]
fn a_change_of_only_prose_files_plans_no_rust_work_and_skips_the_generated_check() {
    let (mode, check) = planned("prose-only", |repo| {
        repo.write("notes/design.md", "design\nmore\n");
        repo.write("site/guide.mdx", "guide\nmore\n");
        repo.write("renovate.json", "{\"extends\": [\"config:base\"]}\n");
    });
    assert_eq!((mode.as_str(), check.as_str()), ("none", "skip"));
}

#[test]
fn a_prose_file_beside_a_source_change_still_plans_the_source() {
    let (mode, _) = planned("prose-and-source", |repo| {
        repo.write("notes/design.md", "design\nmore\n");
        repo.write("crates/other/src/lib.rs", "pub fn o() -> u32 { 2 }\n");
    });
    assert_eq!(mode, "some");
}

#[test]
fn a_prose_file_inside_a_package_still_plans_that_package() {
    let (mode, _) = planned("prose-in-package", |repo| {
        repo.write("crates/other/guide.mdx", "guide\n");
    });
    assert_eq!(mode, "some");
}
