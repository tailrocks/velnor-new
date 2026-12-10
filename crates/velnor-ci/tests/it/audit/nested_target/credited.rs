// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;

use super::trusted::{CREDITED, accepted, lock_text, refused_naming, rejected_by_the_build};
use super::{DEBUG, NESTED_TARGET, audit_recorded, prepared, record};
use crate::io::Repo;

use super::super::{own_units, unit};

fn assert_reads_the_repository(lock: &str) {
    for member in ["app", "lib", "macros"] {
        assert!(lock.contains(&format!(".\t{member}")), "{member}\n{lock}");
    }
}

#[test]
fn every_member_of_the_root_is_credited_with_the_whole_repository() {
    assert_reads_the_repository(&accepted(&prepared()));
}

fn shared_crate(repo: &Repo, build_script: bool, stage: bool) {
    repo.write(
        ".velnor/rust-ci.toml",
        "nested_target_dirs = [\"tests/trybuild\"]\nexclude = [\"shared-crate\"]\n",
    );
    unit(
        repo,
        "rust/lib/Cargo.toml",
        "[package]\nname = \"lib\"\nedition = \"2024\"\n\n[dependencies]\nshared-crate = { path = \"../../shared-crate\" }\n",
    );
    unit(
        repo,
        "rust/Cargo.lock",
        "version = 4\n\n[[package]]\nname = \"app\"\nversion = \"0.0.0\"\n\n[[package]]\nname = \"lib\"\nversion = \"0.0.0\"\ndependencies = [\n \"shared-crate\",\n]\n\n[[package]]\nname = \"macros\"\nversion = \"0.0.0\"\n\n[[package]]\nname = \"shared-crate\"\nversion = \"0.0.0\"\n",
    );
    unit(
        repo,
        "shared-crate/Cargo.toml",
        "[package]\nname = \"shared-crate\"\nedition = \"2024\"\n",
    );
    unit(repo, "shared-crate/src/lib.rs", "");
    unit(repo, "shared-crate/notes.txt", "");
    if build_script {
        unit(repo, "shared-crate/build.rs", "fn main() {}\n");
    }
    unit(
        repo,
        "rust/target/debug/deps/shared_crate-f0000000000000c1.d",
        "out.d: ../shared-crate/src/lib.rs\n",
    );
    unit(
        repo,
        "rust/target/debug/.fingerprint/shared-crate-f0000000000000c1/lib-shared_crate",
        "",
    );
    if stage {
        repo.git(&["add", "--all"]);
    }
}

#[test]
fn a_path_dependency_outside_the_root_is_accepted_and_credited() {
    let repo = prepared();
    shared_crate(&repo, false, true);
    assert_reads_the_repository(&accepted(&repo));
}

#[test]
fn the_dependency_set_comes_from_tracked_content_not_the_working_tree() {
    let repo = prepared();
    shared_crate(&repo, true, true);
    unit(
        &repo,
        "rust/lib/Cargo.toml",
        "[package]\nname = \"lib\"\nedition = \"2024\"\n",
    );
    refused_naming(
        &repo,
        &["shared-crate is a path package with a build script"],
    );
}

fn lock_after_removing_the_declared_root(command: &str) -> String {
    let repo = prepared();
    record(&repo, "cargo", &[command], None);
    fs::remove_dir_all(repo.root().join(NESTED_TARGET))
        .unwrap_or_else(|error| unreachable!("{error}"));
    let output = audit_recorded(&repo);
    assert!(output.status.success(), "{command}: {output:?}");
    lock_text(&repo)
}

#[test]
fn a_declared_root_the_tests_removed_is_still_credited() {
    assert_reads_the_repository(&lock_after_removing_the_declared_root("test"));
    let built = lock_after_removing_the_declared_root("build");
    assert!(
        !built.lines().any(|line| line.starts_with(".\t")),
        "{built}"
    );
}

fn optional_shared_crate(repo: &Repo, build_script: bool) {
    shared_crate(repo, build_script, false);
    unit(
        repo,
        "rust/lib/Cargo.toml",
        "[package]\nname = \"lib\"\nedition = \"2024\"\n\n[dependencies]\nshared-crate = { path = \"../../shared-crate\", optional = true }\n",
    );
    repo.git(&["add", "--all"]);
}

#[test]
fn an_optional_path_dependency_counts_with_its_feature_off() {
    let repo = prepared();
    optional_shared_crate(&repo, true);
    refused_naming(
        &repo,
        &["shared-crate is a path package with a build script"],
    );
    let repo = prepared();
    optional_shared_crate(&repo, false);
    assert_reads_the_repository(&accepted(&repo));
}

#[test]
fn an_unresolved_path_dependency_is_refused_by_name_even_without_a_build_script() {
    let repo = prepared();
    shared_crate(&repo, false, false);
    repo.write(
        ".velnor/rust-ci.toml",
        "nested_target_dirs = [\"tests/trybuild\"]\nexclude = [\"shared-crate\", \"deeper-crate\"]\n",
    );
    unit(
        &repo,
        "shared-crate/Cargo.toml",
        "[package]\nname = \"shared-crate\"\nedition = \"2024\"\n\n[dependencies]\ndeeper-crate = { path = \"../deeper-crate\", optional = true }\n",
    );
    unit(
        &repo,
        "deeper-crate/Cargo.toml",
        "[package]\nname = \"deeper-crate\"\nedition = \"2024\"\n",
    );
    unit(&repo, "deeper-crate/src/lib.rs", "");
    repo.git(&["add", "--all"]);
    refused_naming(
        &repo,
        &["the path dependency deeper-crate is not resolved with all features"],
    );
}

#[test]
fn a_path_package_with_a_build_script_makes_the_root_uncacheable() {
    let repo = prepared();
    unit(
        &repo,
        "rust/lib/Cargo.toml",
        "[package]\nname = \"lib\"\nedition = \"2024\"\nbuild = \"build.rs\"\n",
    );
    unit(&repo, "rust/lib/build.rs", "fn main() {}\n");
    repo.git(&["add", "--all"]);
    own_units(&repo, DEBUG, &["app-build"]);
    refused_naming(
        &repo,
        &["lib is a path package with a build script", "uncacheable"],
    );
}

#[test]
fn a_path_dependency_outside_the_root_with_a_build_script_makes_the_root_uncacheable() {
    let repo = prepared();
    shared_crate(&repo, true, true);
    refused_naming(
        &repo,
        &[
            "shared-crate is a path package with a build script",
            "uncacheable",
        ],
    );
}

#[test]
fn a_registry_package_with_a_build_script_does_not() {
    let repo = prepared();
    unit(
        &repo,
        "rust/.cargo/config.toml",
        "[source.crates-io]\nreplace-with = \"vendored\"\n\n[source.vendored]\ndirectory = \"../vendor\"\n",
    );
    let sum = "0".repeat(64);
    unit(
        &repo,
        "vendor/vend/.cargo-checksum.json",
        &format!("{{\"files\":{{}},\"package\":\"{sum}\"}}"),
    );
    unit(
        &repo,
        "vendor/vend/Cargo.toml",
        "[package]\nname = \"vend\"\nversion = \"1.0.0\"\nedition = \"2021\"\nbuild = \"build.rs\"\n",
    );
    unit(&repo, "vendor/vend/src/lib.rs", "");
    unit(&repo, "vendor/vend/build.rs", "fn main() {}\n");
    unit(
        &repo,
        "rust/lib/Cargo.toml",
        "[package]\nname = \"lib\"\nedition = \"2024\"\n\n[dependencies]\nvend = \"1.0.0\"\n",
    );
    unit(
        &repo,
        "rust/Cargo.lock",
        &format!(
            "version = 4\n\n[[package]]\nname = \"app\"\nversion = \"0.0.0\"\n\n[[package]]\nname = \"lib\"\nversion = \"0.0.0\"\ndependencies = [\n \"vend\",\n]\n\n[[package]]\nname = \"macros\"\nversion = \"0.0.0\"\n\n[[package]]\nname = \"vend\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\nchecksum = \"{sum}\"\n"
        ),
    );
    repo.git(&["add", "--all"]);
    repo.write(
        ".velnor/rust-ci.toml",
        "nested_target_dirs = [\"tests/trybuild\"]\nexclude = [\"vendor\"]\n",
    );
    let lock = accepted(&repo);
    assert!(lock.contains(CREDITED), "{lock}");
}

#[test]
fn a_root_with_no_tracked_cargo_lock_is_refused() {
    let repo = prepared();
    repo.git(&["rm", "-q", "-f", "rust/Cargo.lock"]);
    rejected_by_the_build(&repo, &["rust/Cargo.lock is not committed"]);
}

#[test]
fn a_path_dependency_whose_manifest_is_not_tracked_is_uncacheable() {
    let repo = prepared();
    shared_crate(&repo, false, true);
    repo.git(&["rm", "-q", "-f", "--cached", "shared-crate/src/lib.rs"]);
    refused_naming(&repo, &["cargo metadata --offline --locked", "uncacheable"]);
}
