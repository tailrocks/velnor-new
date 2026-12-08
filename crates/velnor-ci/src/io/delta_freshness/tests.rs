// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::*;

fn tree(name: &str, files: &[&str]) -> PathBuf {
    let root = std::env::temp_dir().join(format!("velnor-fresh-{name}-{}", std::process::id()));
    for file in files {
        let path = root.join(file);
        fs::create_dir_all(path.parent().unwrap_or_else(|| unreachable!()))
            .and_then(|()| fs::write(path, "x"))
            .unwrap_or_else(|e| unreachable!("{e}"));
    }
    fs::canonicalize(root).unwrap_or_else(|e| unreachable!("{e}"))
}

fn found(root: &Path, external: &[&str]) -> Vec<String> {
    let external = external.iter().map(|name| (*name).to_owned()).collect();
    let mut found: Vec<String> = fingerprints(root, &external)
        .unwrap_or_else(|e| unreachable!("{e}"))
        .iter()
        .map(|path| {
            path.strip_prefix(root)
                .unwrap_or_else(|_| unreachable!())
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    found.sort();
    found
}

#[test]
fn the_fingerprint_folders_of_cargo_1100_are_invalidated_and_external_packages_kept() {
    let root = tree(
        "new",
        &[
            "debug/build/app/3374f0e803714d87/fingerprint/lib-app",
            "debug/build/app/3374f0e803714d87/out/libapp.rlib",
            "debug/build/dep/5c64b2dee9af80ce/fingerprint/lib-dep",
            "debug/build/dep/33cec232bab789d1/fingerprint/run-build-script-build-script-build",
            "debug/build/dep/33cec232bab789d1/run/stdout",
        ],
    );
    let all = found(&root, &[]);
    let kept = found(&root, &["dep"]);
    fs::remove_dir_all(&root).unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(
        all,
        [
            "debug/build/app/3374f0e803714d87/fingerprint",
            "debug/build/dep/33cec232bab789d1/fingerprint",
            "debug/build/dep/5c64b2dee9af80ce/fingerprint",
        ]
    );
    assert_eq!(kept, ["debug/build/app/3374f0e803714d87/fingerprint"]);
}

#[test]
fn the_fingerprint_folders_of_older_cargo_are_still_invalidated() {
    let root = tree(
        "old",
        &[
            "debug/.fingerprint/app-3374f0e803714d87/lib-app",
            "debug/.fingerprint/dep-5c64b2dee9af80ce/lib-dep",
            "debug/deps/libapp-3374f0e803714d87.rlib",
        ],
    );
    let all = found(&root, &[]);
    let kept = found(&root, &["dep"]);
    fs::remove_dir_all(&root).unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(all.len(), 2, "{all:?}");
    assert_eq!(kept, ["debug/.fingerprint/app-3374f0e803714d87"]);
}

#[test]
fn an_unreadable_lockfile_keeps_no_fingerprint() {
    let root = tree("lock", &["a/x"]);
    let kept = |text: Option<&str>| {
        let lock = root.join("Cargo.lock");
        match text {
            Some(text) => fs::write(&lock, text).unwrap_or_else(|e| unreachable!("{e}")),
            None => drop(fs::remove_file(&lock)),
        }
        kept_packages(&root, Some(&Impact::Nothing))
    };
    let registry = "[[package]]\nname = \"dep\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n";
    assert_eq!(kept(Some(registry)), BTreeSet::from(["dep".to_owned()]));
    let nameless = format!("{registry}\n[[package]]\nversion = \"1.0.0\"\n");
    let results = [kept(Some(&nameless)), kept(Some("[[package")), kept(None)];
    fs::remove_dir_all(&root).unwrap_or_else(|e| unreachable!("{e}"));
    assert!(results.iter().all(BTreeSet::is_empty), "{results:?}");
}

#[test]
fn unreadable_repository_facts_keep_no_local_fingerprint() {
    let root = tree("facts", &["a/x"]);
    let impact = affected_packages(&root, &root, ["app/src/lib.rs"]);
    fs::remove_dir_all(&root).unwrap_or_else(|e| unreachable!("{e}"));
    assert!(impact.is_none());
}

#[test]
fn a_path_package_sharing_a_members_name_keeps_no_fingerprint() {
    let root = tree("collision", &["a/x"]);
    let lock = "[[package]]\nname = \"spare\"\nversion = \"0.1.0\"\n\n[[package]]\nname = \"spare\"\nversion = \"0.2.0\"\n\n[[package]]\nname = \"app\"\nversion = \"0.1.0\"\n";
    fs::write(root.join("Cargo.lock"), lock).unwrap_or_else(|e| unreachable!("{e}"));
    let id = |name: &str, version: &str| (name.to_owned(), version.to_owned(), None);
    let unaffected = BTreeSet::from([id("spare", "0.1.0"), id("app", "0.1.0")]);
    let kept = kept_packages(&root, Some(&Impact::Unaffected(unaffected)));
    fs::remove_dir_all(&root).unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(kept, BTreeSet::from(["app".to_owned()]));
}

#[test]
fn an_outer_receipt_does_not_excuse_a_nested_target_unit() {
    let root = tree(
        "nested",
        &["tests/trybuild/debug/build/app/3374f0e803714d87/fingerprint/lib-app"],
    );
    let unit = root.join("tests/trybuild/debug/build/app/3374f0e803714d87");
    fs::write(
        root.join(".velnor-invalidated-units"),
        "tests/trybuild/debug/build/app/3374f0e803714d87\n",
    )
    .unwrap_or_else(|e| unreachable!("{e}"));
    let excused = invalidated_unit(&unit, "tests/trybuild/debug");
    fs::remove_dir_all(&root).unwrap_or_else(|e| unreachable!("{e}"));
    assert!(!excused);
}

#[test]
fn a_receipt_write_failure_keeps_every_fingerprint() {
    let root = tree("receipt-failure", &["fingerprint/lib-app"]);
    let fingerprint = root.join("fingerprint");
    let missing_target = root.join("missing");
    let result = record_then_remove(
        &missing_target,
        &BTreeSet::new(),
        std::slice::from_ref(&fingerprint),
    );
    let remains = fingerprint.exists();
    fs::remove_dir_all(&root).unwrap_or_else(|e| unreachable!("{e}"));
    assert!(result.is_err());
    assert!(remains);
}

#[test]
fn saving_inputs_removes_the_invalidation_receipt() {
    let root = tree("receipt-save", &[".velnor-invalidated-units"]);
    fs::write(root.join(".velnor-invalidated-units"), "").unwrap_or_else(|e| unreachable!("{e}"));
    remove_invalidation_receipt(&root).unwrap_or_else(|e| unreachable!("{e}"));
    let removed = !root.join(".velnor-invalidated-units").exists();
    fs::remove_dir_all(&root).unwrap_or_else(|e| unreachable!("{e}"));
    assert!(removed);
}

#[test]
fn saving_removes_only_receipt_units_without_fingerprints() {
    let root = tree(
        "receipt-cleanup",
        &[
            "debug/build/orphan/1111111111111111/deps/orphan.d",
            "debug/build/rebuilt/2222222222222222/fingerprint/lib-rebuilt",
            "debug/build/unlisted/3333333333333333/deps/unlisted.d",
        ],
    );
    fs::write(
        root.join(".velnor-invalidated-units"),
        "debug/build/orphan/1111111111111111\ndebug/build/rebuilt/2222222222222222\n",
    )
    .unwrap_or_else(|e| unreachable!("{e}"));
    remove_invalidation_receipt(&root).unwrap_or_else(|e| unreachable!("{e}"));
    let orphan_removed = !root.join("debug/build/orphan/1111111111111111").exists();
    let rebuilt_kept = root.join("debug/build/rebuilt/2222222222222222").exists();
    let unlisted_kept = root.join("debug/build/unlisted/3333333333333333").exists();
    let receipt_removed = !root.join(".velnor-invalidated-units").exists();
    fs::remove_dir_all(&root).unwrap_or_else(|e| unreachable!("{e}"));
    assert!(orphan_removed && rebuilt_kept && unlisted_kept && receipt_removed);
}

#[test]
fn a_receipt_entry_that_leaves_the_target_is_refused() {
    let root = tree(
        "receipt-escape",
        &["outside/build/app/1111111111111111/out/app.d"],
    );
    let target = root.join("target");
    fs::create_dir_all(&target).unwrap_or_else(|e| unreachable!("{e}"));
    fs::write(
        target.join(".velnor-invalidated-units"),
        "../build/app/1111111111111111\n",
    )
    .unwrap_or_else(|e| unreachable!("{e}"));
    let result = remove_invalidation_receipt(&target);
    let outside_kept = root.join("outside/build/app/1111111111111111").is_dir();
    fs::remove_dir_all(&root).unwrap_or_else(|e| unreachable!("{e}"));
    assert!(result.is_err());
    assert!(outside_kept);
}

#[test]
fn a_malformed_receipt_entry_removes_no_listed_unit() {
    let root = tree(
        "receipt-order",
        &["target/debug/build/app/1111111111111111/out/app.d"],
    );
    let target = root.join("target");
    fs::write(
        target.join(".velnor-invalidated-units"),
        "debug/build/app/1111111111111111\n../build/app/2222222222222222\n",
    )
    .unwrap_or_else(|e| unreachable!("{e}"));
    let result = remove_invalidation_receipt(&target);
    let kept = target.join("debug/build/app/1111111111111111").is_dir();
    fs::remove_dir_all(&root).unwrap_or_else(|e| unreachable!("{e}"));
    assert!(result.is_err());
    assert!(kept);
}

#[cfg(unix)]
#[test]
fn a_receipt_unit_behind_a_symlink_removes_no_listed_unit() {
    let root = tree(
        "receipt-symlink",
        &[
            "target/debug/build/app/1111111111111111/out/app.d",
            "elsewhere/2222222222222222/out/other.d",
        ],
    );
    let target = root.join("target");
    std::os::unix::fs::symlink(root.join("elsewhere"), target.join("debug/build/link"))
        .unwrap_or_else(|e| unreachable!("{e}"));
    fs::write(
        target.join(".velnor-invalidated-units"),
        "debug/build/app/1111111111111111\ndebug/build/link/2222222222222222\n",
    )
    .unwrap_or_else(|e| unreachable!("{e}"));
    let result = remove_invalidation_receipt(&target);
    let kept = target.join("debug/build/app/1111111111111111").is_dir();
    let outside_kept = root.join("elsewhere/2222222222222222").is_dir();
    fs::remove_dir_all(&root).unwrap_or_else(|e| unreachable!("{e}"));
    assert!(result.is_err());
    assert!(kept);
    assert!(outside_kept);
}

#[test]
fn a_receipt_entry_naming_a_file_removes_nothing() {
    let root = tree(
        "receipt-file",
        &[
            "target/debug/build/app/1111111111111111/out/app.d",
            "target/debug/build/app/2222222222222222",
        ],
    );
    let target = root.join("target");
    fs::write(
        target.join(".velnor-invalidated-units"),
        "debug/build/app/1111111111111111\ndebug/build/app/2222222222222222\n",
    )
    .unwrap_or_else(|e| unreachable!("{e}"));
    let result = remove_invalidation_receipt(&target);
    let unit_kept = target.join("debug/build/app/1111111111111111").is_dir();
    let file_kept = target.join("debug/build/app/2222222222222222").is_file();
    fs::remove_dir_all(&root).unwrap_or_else(|e| unreachable!("{e}"));
    assert!(result.is_err());
    assert!(unit_kept);
    assert!(file_kept);
}

#[path = "receipt_tests.rs"]
mod receipt_tests;
