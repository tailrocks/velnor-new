// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::outside_fixture::{APP_DEPS, Fixture, SOMEWHERE, fake_dependency_listing, units};
use super::outside_reads::lock;
use super::{unit, velnor_ci};
use crate::io::Repo;

fn with_cargo(repo: &Repo, cargo: &std::path::Path) -> std::process::Output {
    let mut command = velnor_ci();
    command
        .current_dir(repo.root())
        .env("CARGO_HOME", format!("{SOMEWHERE}/cargo-home"))
        .env("CARGO", cargo)
        .env_remove("CARGO_PKG_NAME")
        .args(["inputs", "audit", "--write"]);
    velnor_test_support::isolate_mise(&mut command, repo.root());
    let output = command.output().unwrap_or_else(|e| unreachable!("{e}"));
    velnor_test_support::assert_no_temporary_mise_links();
    output
}

const DEP: &str = "{\"source\":\"registry+https://github.com/rust-lang/crates.io-index\",\"manifest_path\":\"/velnor-test-elsewhere/cargo-home/registry/src/index/dep-1.0.0/Cargo.toml\"}";
const OPTIONAL: &str = "{\"source\":\"registry+https://github.com/rust-lang/crates.io-index\",\"manifest_path\":\"/velnor-test-elsewhere/cargo-home/registry/src/index/optional-2.0.0/Cargo.toml\"}";
const OWN: &str = "{\"source\":null,\"manifest_path\":\"/velnor-test-elsewhere/own/Cargo.toml\"}";

fn lists(packages: &[&str]) -> String {
    format!("echo '{{\"packages\":[{}]}}'", packages.join(","))
}

fn fails(message: &str) -> String {
    format!("echo '{message}' >&2\nexit 1")
}

fn listing(base: &str, all_features: &str) -> String {
    format!(
        "case \" $* \" in\n*\" --locked \"*) ;;\n*) echo unlocked >&2; exit 1;;\nesac\ncase \" $* \" in\n*\" --all-features \"*) {all_features};;\n*) {base};;\nesac"
    )
}

fn reading(registry_directory: &str) -> Fixture {
    let repo = units();
    unit(
        &repo,
        APP_DEPS,
        &format!(
            "out.d: app/src/lib.rs {SOMEWHERE}/cargo-home/registry/src/index/{registry_directory}/src/lib.rs\n"
        ),
    );
    repo
}

#[test]
fn a_read_of_a_locked_registry_package_is_still_accepted() {
    let repo = reading("dep-1.0.0");
    let both = lists(&[DEP, OWN]);
    let cargo = fake_dependency_listing(&repo, &listing(&both, &both));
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
    let both = lists(&[DEP, OWN]);
    let cargo = fake_dependency_listing(&repo, &listing(&both, &both));
    let refused = with_cargo(&repo, &cargo);
    let message = String::from_utf8_lossy(&refused.stderr);
    assert_eq!(refused.status.code(), Some(1), "{message}");
    assert!(message.contains("payload.txt"), "{message}");
    assert!(lock(&repo).is_none());
}

#[test]
fn a_failing_metadata_listing_refuses_an_outside_read() {
    let repo = reading("dep-1.0.0");
    let broken = fails("broken");
    let cargo = fake_dependency_listing(&repo, &listing(&broken, &broken));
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
    let repo = reading("dep-1.0.0");
    let cargo = fake_dependency_listing(&repo, &listing(&lists(&[]), &lists(&[DEP])));
    let result = with_cargo(&repo, &cargo);
    assert!(result.status.success(), "{result:?}");
}

#[test]
fn a_read_of_a_locked_package_is_accepted_when_the_all_features_listing_fails() {
    let repo = reading("dep-1.0.0");
    let cargo = fake_dependency_listing(&repo, &listing(&lists(&[DEP]), &fails("offline")));
    let result = with_cargo(&repo, &cargo);
    assert!(result.status.success(), "{result:?}");
    assert!(!lock(&repo).unwrap_or_default().contains("dep-1.0.0"));
}

#[test]
fn a_failing_default_listing_refuses_an_outside_read_even_when_the_all_features_listing_works() {
    let repo = reading("dep-1.0.0");
    let cargo =
        fake_dependency_listing(&repo, &listing(&fails("lock out of date"), &lists(&[DEP])));
    let refused = with_cargo(&repo, &cargo);
    let message = String::from_utf8_lossy(&refused.stderr);
    assert_eq!(refused.status.code(), Some(1), "{message}");
    assert!(
        message.contains("cannot list the dependency source directories: lock out of date"),
        "{message}"
    );
    assert!(lock(&repo).is_none());
}

#[test]
fn a_read_that_only_the_failed_all_features_listing_would_name_is_refused() {
    let repo = reading("optional-2.0.0");
    let cargo = fake_dependency_listing(&repo, &listing(&lists(&[DEP]), &fails("offline")));
    let refused = with_cargo(&repo, &cargo);
    let message = String::from_utf8_lossy(&refused.stderr);
    assert_eq!(refused.status.code(), Some(1), "{message}");
    assert!(message.contains("optional-2.0.0"), "{message}");
    assert!(lock(&repo).is_none());
}

#[test]
fn a_stale_locked_all_features_listing_does_not_retry_unlocked() {
    let repo = reading("optional-2.0.0");
    let all_features = format!(
        "case \" $* \" in
*\" --all-features \"*)
    case \" $* \" in
    *\" --locked \"*) {locked};;
    *) {unlocked};;
    esac;;
*)
    case \" $* \" in
    *\" --locked \"*) {base};;
    *) echo unlocked >&2; exit 1;;
    esac;;
esac",
        locked = fails("stale lockfile"),
        unlocked = lists(&[DEP, OPTIONAL, OWN]),
        base = lists(&[OWN]),
    );
    let cargo = fake_dependency_listing(&repo, &all_features);
    let refused = with_cargo(&repo, &cargo);
    let message = String::from_utf8_lossy(&refused.stderr);
    assert_eq!(refused.status.code(), Some(1), "{message}");
    assert!(message.contains("optional-2.0.0"), "{message}");
    assert!(lock(&repo).is_none());
}
