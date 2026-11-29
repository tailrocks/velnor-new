// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::delta::success;
use crate::delta_freshness::{Fixture, assert_units};

fn restored_after(path: &str, contents: &str) -> Fixture {
    let mut fixture = Fixture::unbuilt("delta-scoped-fingerprints", false);
    fixture.repo.write("docs/setup.md", "one\n");
    fixture.build_baseline(false);
    success(&fixture.helper(&["inputs", "save"]).0);
    fixture.delta("stage");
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
fn a_source_change_invalidates_only_the_packages_that_own_it() {
    let fixture = restored_after("app/src/lib.rs", "pub fn value() -> u32 { 3 }\n");
    assert_units(
        &fixture.build(),
        &["app", "peer", "local", "stable"],
        &["spare"],
    );
}
