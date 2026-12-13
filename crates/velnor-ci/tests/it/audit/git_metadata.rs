// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;

use super::own_units::{link_builds, own_units};
use super::{audit, unit, workspace_below_the_root};

#[test]
fn build_script_git_metadata_watches_do_not_pollute_the_inputs_lock() {
    let repo = workspace_below_the_root();
    let target = "rust/target/debug";
    own_units(&repo, target, &[]);
    unit(
        &repo,
        &format!("{target}/deps/app-0000000000000001.d"),
        "out.d: app/src/lib.rs\n",
    );
    unit(
        &repo,
        &format!("{target}/deps/it-0000000000000002.d"),
        "out.d: app/tests/it.rs\n",
    );
    unit(
        &repo,
        &format!("{target}/deps/it-0000000000000003.d"),
        "out.d: lib/tests/it.rs\n",
    );
    unit(
        &repo,
        &format!("{target}/.fingerprint/app-0000000000000001/lib-app"),
        "",
    );
    unit(
        &repo,
        &format!("{target}/.fingerprint/app-0000000000000002/test-integration-test-it"),
        "",
    );
    unit(
        &repo,
        &format!("{target}/.fingerprint/lib-0000000000000003/test-integration-test-it"),
        "",
    );
    unit(
        &repo,
        &format!("{target}/build/lib-0000000000000006/build_script_build-0000000000000006.d"),
        "out.d: lib/build.rs\n",
    );
    unit(
        &repo,
        &format!("{target}/build/lib-0000000000000005/output"),
        "cargo:rerun-if-changed=build.rs\n",
    );
    unit(
        &repo,
        &format!("{target}/build/app-000000000000000b/build_script_build-000000000000000b.d"),
        "out.d: app/build.rs\n",
    );
    unit(
        &repo,
        &format!("{target}/build/app-000000000000000c/output"),
        "cargo:rerun-if-changed=../../.git/HEAD\ncargo:rerun-if-changed=../../.git/refs/heads/main\ncargo:rerun-if-changed=../../.git/refs/tags\ncargo:rerun-if-changed=../../shared/app-build.txt\n",
    );
    link_builds(&repo, target);
    super::inventory::build(
        &repo,
        &format!("{target}/build/lib-0000000000000005/output"),
        None,
    );
    super::inventory::build(
        &repo,
        &format!("{target}/build/app-000000000000000c/output"),
        None,
    );

    let written = audit(&repo, &["--write"]);
    assert!(written.status.success(), "{written:?}");
    let lock = repo.root().join(".velnor/rust-inputs.lock");
    assert_eq!(
        fs::read_to_string(&lock).unwrap_or_else(|e| unreachable!("{e}")),
        "shared/app-build.txt\tapp\n"
    );

    repo.git(&["add", "--all"]);
    let current = audit(&repo, &[]);
    assert_eq!(current.status.code(), Some(0), "{current:?}");
}
