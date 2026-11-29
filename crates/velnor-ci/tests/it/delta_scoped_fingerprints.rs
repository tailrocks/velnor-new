// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::delta_freshness::{Fixture, assert_units};

fn restored_after(path: &str, contents: &str) -> Fixture {
    let mut fixture = Fixture::unbuilt("delta-scoped-fingerprints", false);
    fixture.repo.write("docs/setup.md", "one\n");
    fixture.build_baseline(false);
    fixture.incomplete_watchsets(false);
    fixture.change(path, contents);
    fixture.restore();
    fixture
}

#[test]
fn a_docs_only_change_keeps_every_path_package_fingerprint() {
    let fixture = restored_after("docs/setup.md", "two\n");
    assert_units(
        &fixture.build(),
        &[],
        &["app", "peer", "spare", "local", "stable"],
    );
}

#[test]
fn a_source_change_keeps_the_fingerprints_of_the_members_it_does_not_reach() {
    let fixture = restored_after("app/src/lib.rs", "pub fn value() -> u32 { 3 }\n");
    assert_units(
        &fixture.build(),
        &["app", "peer", "local", "stable"],
        &["spare"],
    );
}

#[test]
fn a_member_built_from_a_file_outside_the_root_is_recompiled_when_that_file_changes() {
    let mut fixture = Fixture::unbuilt("delta-outside-lib", true);
    fixture.repo.write(
        "nested/spare/Cargo.toml",
        "[package]\nname='spare'\nversion='0.1.0'\nedition='2024'\n[lib]\npath='../../outer/src/lib.rs'\n",
    );
    fixture.build_baseline(true);
    fixture.incomplete_watchsets(false);
    fixture.change("../outer/src/lib.rs", "pub fn value() -> u32 { 2 }\n");
    fixture.restore();
    assert_units(&fixture.build(), &["spare"], &[]);
}

#[test]
fn a_target_that_matches_no_root_invalidates_every_fingerprint() {
    let mut fixture = Fixture::unbuilt("delta-no-root", false);
    fixture.repo.write(
        ".cargo/config.toml",
        "[build]\njobs=2\ntarget-dir='elsewhere'\n",
    );
    fixture.repo.write("docs/setup.md", "one\n");
    fixture.build_baseline(false);
    fixture.incomplete_watchsets(false);
    fixture.change("docs/setup.md", "two\n");
    fixture.restore();
    assert_units(
        &fixture.build(),
        &["app", "peer", "spare", "local", "stable"],
        &[],
    );
}
