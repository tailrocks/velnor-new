// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::outside_reads::{APP_DEPS, SOMEWHERE, fake_cargo, lock, units};
use super::{unit, velnor_ci};
use crate::io::Repo;

fn with_cargo(repo: &Repo, cargo: &std::path::Path) -> std::process::Output {
    velnor_ci()
        .current_dir(repo.root())
        .env("CARGO_HOME", format!("{SOMEWHERE}/cargo-home"))
        .env("CARGO", cargo)
        .args(["inputs", "audit", "--write"])
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"))
}

const LOCKED: &str = "echo '{\"packages\":[{\"source\":\"registry+https://github.com/rust-lang/crates.io-index\",\"manifest_path\":\"/velnor-test-elsewhere/cargo-home/registry/src/index/dep-1.0.0/Cargo.toml\"},{\"source\":null,\"manifest_path\":\"/velnor-test-elsewhere/own/Cargo.toml\"}]}'";

#[test]
fn a_read_of_a_locked_registry_package_is_still_accepted() {
    let repo = units();
    unit(
        &repo,
        APP_DEPS,
        &format!(
            "out.d: app/src/lib.rs {SOMEWHERE}/cargo-home/registry/src/index/dep-1.0.0/src/lib.rs\n"
        ),
    );
    let cargo = fake_cargo(&repo, LOCKED);
    let result = with_cargo(&repo, &cargo);
    assert!(result.status.success(), "{result:?}");
    assert!(!lock(&repo).unwrap_or_default().contains("dep-1.0.0"));
}

#[test]
fn a_file_linked_into_the_registry_outside_a_locked_package_refuses_the_audit() {
    let repo = units();
    unit(
        &repo,
        APP_DEPS,
        &format!("out.d: app/src/lib.rs {SOMEWHERE}/cargo-home/registry/src/x/payload.txt\n"),
    );
    let cargo = fake_cargo(&repo, LOCKED);
    let refused = with_cargo(&repo, &cargo);
    let message = String::from_utf8_lossy(&refused.stderr);
    assert_eq!(refused.status.code(), Some(1), "{message}");
    assert!(message.contains("payload.txt"), "{message}");
    assert!(lock(&repo).is_none());
}

#[test]
fn a_failing_metadata_listing_refuses_an_outside_read() {
    let repo = units();
    unit(
        &repo,
        APP_DEPS,
        &format!(
            "out.d: app/src/lib.rs {SOMEWHERE}/cargo-home/registry/src/index/dep-1.0.0/src/lib.rs\n"
        ),
    );
    let cargo = fake_cargo(&repo, "echo broken >&2\nexit 1");
    let refused = with_cargo(&repo, &cargo);
    let message = String::from_utf8_lossy(&refused.stderr);
    assert_eq!(refused.status.code(), Some(1), "{message}");
    assert!(
        message.contains("cannot list the dependency source directories: broken"),
        "{message}"
    );
    assert!(lock(&repo).is_none());
}

#[test]
fn a_read_of_an_optional_dependency_enabled_by_the_build_is_accepted() {
    let repo = units();
    unit(
        &repo,
        APP_DEPS,
        &format!(
            "out.d: app/src/lib.rs {SOMEWHERE}/cargo-home/registry/src/index/dep-1.0.0/src/lib.rs\n"
        ),
    );
    let body = format!(
        "case \" $* \" in\n*\" --all-features \"*) {LOCKED};;\n*) echo '{{\"packages\":[]}}';;\nesac"
    );
    let cargo = fake_cargo(&repo, &body);
    let result = with_cargo(&repo, &cargo);
    assert!(result.status.success(), "{result:?}");
}
