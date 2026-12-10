// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;

use crate::delta_freshness::{Fixture, assert_units};

fn fixture(name: &str, tracked_source: bool) -> Fixture {
    let mut fixture = Fixture::unbuilt(name, false);
    if !tracked_source {
        fixture.repo.write(".gitignore", "app/src/lib.md\n");
    }
    fixture.repo.write(
        "app/Cargo.toml",
        "[package]\nname='app'\nversion='0.1.0'\nedition='2024'\n[lib]\npath='src/lib.md'\n",
    );
    fixture.repo.write(
        "spare/Cargo.toml",
        "[package]\nname='spare'\nversion='0.1.0'\nedition='2024'\n[dependencies]\nlocal={path='../local'}\nstable={path='../stable'}\n",
    );
    fixture.repo.write(
        "app/src/lib.md",
        "mod stable;\npub fn value() -> u32 { stable::touch(); 1 }\n",
    );
    fs::remove_file(fixture.directory.join("app/src/lib.rs"))
        .unwrap_or_else(|e| unreachable!("{e}"));
    fixture.build_baseline(false);
    fixture.incomplete_watchsets(false);
    fixture.change("spare/src/lib.rs", "pub fn value() -> u32 { 2 }\n");
    fixture.restore();
    fixture
}

#[test]
fn a_non_rust_target_source_keeps_the_member_and_its_dependents_fresh() {
    let fixture = fixture("delta-target-source-tracked", true);
    assert_units(&fixture.build(), &["spare"], &["app", "peer"]);
}

#[test]
fn an_untracked_non_rust_target_source_rechecks_the_member_and_its_dependents() {
    let fixture = fixture("delta-target-source-untracked", false);
    assert_units(&fixture.build(), &["spare", "app", "peer"], &[]);
}
