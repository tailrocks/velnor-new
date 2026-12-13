// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn target_triple_receipts_are_written_looked_up_and_cleaned_at_the_target_root() {
    let root = tree(
        "triple-receipt",
        &[
            "target/.rustc_info.json",
            "target/x86_64-unknown-linux-gnu/debug/build/app/1111111111111111/out/app-1111111111111111.d",
        ],
    );
    let target = root.join("target");
    let unit = target.join("x86_64-unknown-linux-gnu/debug/build/app/1111111111111111");
    let relative = unit
        .strip_prefix(&target)
        .unwrap_or_else(|_| unreachable!())
        .to_string_lossy()
        .into_owned();
    record_then_remove(&target, &BTreeSet::from([relative.clone()]), &[])
        .unwrap_or_else(|error| unreachable!("{error}"));
    fs::write(
        target
            .join("x86_64-unknown-linux-gnu")
            .join(".velnor-invalidated-units"),
        "debug/build/app/2222222222222222\n",
    )
    .unwrap_or_else(|error| unreachable!("{error}"));
    let written = fs::read_to_string(target.join(".velnor-invalidated-units"))
        .unwrap_or_else(|error| unreachable!("{error}"));
    let excused = invalidated_unit(&unit, "x86_64-unknown-linux-gnu/debug");
    let valid = cargo_unit_path(Path::new(&relative));
    remove_invalidation_receipt(&target).unwrap_or_else(|error| unreachable!("{error}"));
    let removed = !unit.exists();
    fs::remove_dir_all(&root).unwrap_or_else(|error| unreachable!("{error}"));
    assert_eq!(written, format!("{relative}\n"));
    assert!(valid && excused && removed);
}

#[test]
fn a_nested_foreign_target_is_not_looked_up_as_an_outer_triple_receipt() {
    let root = tree(
        "nested-triple-receipt",
        &[
            "target/.rustc_info.json",
            "target/tests/trybuild/.rustc_info.json",
            "target/tests/trybuild/debug/build/app/1111111111111111/out/app.d",
        ],
    );
    let unit = root.join("target/tests/trybuild/debug/build/app/1111111111111111");
    fs::write(
        root.join("target/.velnor-invalidated-units"),
        "tests/trybuild/debug/build/app/1111111111111111\n",
    )
    .unwrap_or_else(|error| unreachable!("{error}"));
    let excused = invalidated_unit(&unit, "tests/trybuild/debug");
    fs::remove_dir_all(&root).unwrap_or_else(|error| unreachable!("{error}"));
    assert!(!excused);
}

#[test]
fn a_triple_named_target_root_does_not_use_its_outer_receipt() {
    let root = tree(
        "triple-named-root",
        &[
            "target/x86_64-unknown-linux-gnu/.rustc_info.json",
            "target/x86_64-unknown-linux-gnu/debug/build/app/1111111111111111/out/app.d",
        ],
    );
    let target = root.join("target/x86_64-unknown-linux-gnu");
    let unit = target.join("debug/build/app/1111111111111111");
    fs::write(
        root.join("target/.velnor-invalidated-units"),
        "x86_64-unknown-linux-gnu/debug/build/app/1111111111111111\n",
    )
    .unwrap_or_else(|error| unreachable!("{error}"));
    let excused = invalidated_unit(&unit, "debug");
    fs::remove_dir_all(&root).unwrap_or_else(|error| unreachable!("{error}"));
    assert!(!excused);
}

#[test]
fn saving_removes_exports_owned_only_by_an_invalidated_unit() {
    let hash = "1111111111111111";
    let root = tree(
        "receipt-exports",
        &[
            "debug/build/app/1111111111111111/out/app-1111111111111111.d",
            "debug/libapp-1111111111111111.rlib",
            "debug/libapp-1111111111111111.d",
            "debug/deps/libapp-1111111111111111.rmeta",
        ],
    );
    fs::write(
        root.join(".velnor-invalidated-units"),
        format!("debug/build/app/{hash}\n"),
    )
    .unwrap_or_else(|error| unreachable!("{error}"));
    remove_invalidation_receipt(&root).unwrap_or_else(|error| unreachable!("{error}"));
    let unit_removed = !root.join(format!("debug/build/app/{hash}")).exists();
    let top_exports_removed = !root.join(format!("debug/libapp-{hash}.rlib")).exists()
        && !root.join(format!("debug/libapp-{hash}.d")).exists();
    let deps_export_removed = !root
        .join(format!("debug/deps/libapp-{hash}.rmeta"))
        .exists();
    fs::remove_dir_all(&root).unwrap_or_else(|error| unreachable!("{error}"));
    assert!(unit_removed && top_exports_removed && deps_export_removed);
}

#[test]
fn saving_keeps_exports_also_owned_by_a_remaining_unit() {
    let root = tree(
        "receipt-shared-exports",
        &[
            "debug/build/app/1111111111111111/out/app-1111111111111111.d",
            "debug/build/app/2222222222222222/fingerprint/lib-app",
            "debug/build/app/2222222222222222/out/app-2222222222222222.d",
            "debug/libapp.rlib",
            "debug/deps/libapp.d",
        ],
    );
    fs::write(
        root.join(".velnor-invalidated-units"),
        "debug/build/app/1111111111111111\n",
    )
    .unwrap_or_else(|error| unreachable!("{error}"));
    remove_invalidation_receipt(&root).unwrap_or_else(|error| unreachable!("{error}"));
    let removed_unit = !root.join("debug/build/app/1111111111111111").exists();
    let kept_unit = root.join("debug/build/app/2222222222222222").is_dir();
    let top_export_kept = root.join("debug/libapp.rlib").is_file();
    let deps_export_kept = root.join("debug/deps/libapp.d").is_file();
    fs::remove_dir_all(&root).unwrap_or_else(|error| unreachable!("{error}"));
    assert!(removed_unit && kept_unit && top_export_kept && deps_export_kept);
}

#[cfg(unix)]
#[test]
fn a_symlinked_export_refuses_before_any_receipt_removal() {
    let root = tree(
        "receipt-export-symlink",
        &[
            "target/debug/build/app/1111111111111111/out/app-1111111111111111.d",
            "outside/libapp.rlib",
        ],
    );
    let target = root.join("target");
    std::os::unix::fs::symlink(
        root.join("outside/libapp.rlib"),
        target.join("debug/libapp.rlib"),
    )
    .unwrap_or_else(|error| unreachable!("{error}"));
    fs::write(
        target.join(".velnor-invalidated-units"),
        "debug/build/app/1111111111111111\n",
    )
    .unwrap_or_else(|error| unreachable!("{error}"));
    let result = remove_invalidation_receipt(&target);
    let unit_kept = target.join("debug/build/app/1111111111111111").is_dir();
    let receipt_kept = target.join(".velnor-invalidated-units").is_file();
    let export_kept = target.join("debug/libapp.rlib").is_symlink();
    fs::remove_dir_all(&root).unwrap_or_else(|error| unreachable!("{error}"));
    assert!(result.is_err());
    assert!(unit_kept && receipt_kept && export_kept);
}

#[test]
fn a_hyphenated_target_root_does_not_use_its_parent_receipt() {
    let root = tree(
        "hyphenated-root",
        &[
            ".rustc_info.json",
            "foo-bar/debug/build/app/1111111111111111/out/app.d",
        ],
    );
    let unit = root.join("foo-bar/debug/build/app/1111111111111111");
    fs::write(
        root.join(".velnor-invalidated-units"),
        "foo-bar/debug/build/app/1111111111111111\n",
    )
    .unwrap_or_else(|error| unreachable!("{error}"));
    let excused = invalidated_unit(&unit, "debug");
    fs::write(
        root.join("foo-bar/.velnor-invalidated-units"),
        "debug/build/app/1111111111111111\n",
    )
    .unwrap_or_else(|error| unreachable!("{error}"));
    let excused_at_own_root = invalidated_unit(&unit, "debug");
    fs::remove_dir_all(&root).unwrap_or_else(|error| unreachable!("{error}"));
    assert!(!excused);
    assert!(excused_at_own_root);
}

#[test]
fn saving_removes_example_exports_owned_only_by_an_invalidated_unit() {
    let root = tree(
        "example-export",
        &[
            "target/debug/build/app/1111111111111111/out/app-1111111111111111.d",
            "target/debug/examples/app.d",
        ],
    );
    let target = root.join("target");
    fs::write(
        target.join(".velnor-invalidated-units"),
        "debug/build/app/1111111111111111\n",
    )
    .unwrap_or_else(|error| unreachable!("{error}"));
    let result = remove_invalidation_receipt(&target);
    let export_kept = target.join("debug/examples/app.d").exists();
    fs::remove_dir_all(&root).unwrap_or_else(|error| unreachable!("{error}"));
    assert!(result.is_ok());
    assert!(!export_kept);
}
