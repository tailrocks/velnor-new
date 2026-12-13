// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;

use super::{audit, own_units, unit, workspace_below_the_root};
use crate::io::Repo;

const TARGET: &str = "rust/target/debug";
const LIB_DEPS: &str = "rust/target/debug/deps/lib-f000000000000005.d";
const APP_OUTPUT: &str = "rust/target/debug/build/app-f000000000000004/output";
const LIB_FINGERPRINT: &str = "rust/target/debug/.fingerprint/lib-f000000000000005/lib-lib.json";
const RUN: &str =
    "rust/target/debug/.fingerprint/lib-f000000000000008/run-build-script-build-script-build";

fn built_with_an_include() -> Repo {
    let repo = workspace_below_the_root();
    own_units(&repo, TARGET, &[]);
    unit(&repo, ".gitignore", "target/\npayload.bin\n");
    unit(&repo, "rust/lib/src/data.txt", "tracked bytes\n");
    repo.git(&["add", "--all"]);
    unit(&repo, APP_OUTPUT, "cargo:rerun-if-changed=build.rs\n");
    super::inventory::build(&repo, APP_OUTPUT, None);
    unit(
        &repo,
        LIB_FINGERPRINT,
        "{\"deps\":[[0,\"build_script_build\",false,1]]}",
    );
    unit(&repo, RUN, "0100000000000000");
    repo
}

fn names_the_include(repo: &Repo) {
    unit(repo, LIB_DEPS, "out.d: lib/src/lib.rs lib/src/data.txt\n");
}

fn lock_exists(repo: &Repo) -> bool {
    repo.root().join(".velnor/rust-inputs.lock").exists()
}

#[test]
fn a_build_script_that_hard_links_an_ignored_file_over_a_tracked_include_refuses_the_audit() {
    let repo = built_with_an_include();
    let data = repo.root().join("rust/lib/src/data.txt");
    let payload = repo.root().join("rust/lib/payload.bin");
    fs::write(&payload, "untracked bytes\n").unwrap_or_else(|e| unreachable!("{e}"));
    fs::remove_file(&data).unwrap_or_else(|e| unreachable!("{e}"));
    fs::hard_link(&payload, &data).unwrap_or_else(|e| unreachable!("{e}"));
    names_the_include(&repo);
    let refused = audit(&repo, &["--write"]);
    let message = String::from_utf8_lossy(&refused.stderr);
    assert_eq!(refused.status.code(), Some(1), "{message}");
    assert!(
        message.contains("bytes differ from the git index"),
        "{message}"
    );
    assert!(message.contains("lib/src/data.txt"), "{message}");
    assert!(!lock_exists(&repo));
}

#[test]
fn a_tracked_include_with_its_tracked_bytes_is_credited_as_before() {
    let repo = built_with_an_include();
    names_the_include(&repo);
    let credited = audit(&repo, &["--write"]);
    let message = String::from_utf8_lossy(&credited.stderr);
    assert!(credited.status.success(), "{message}");
    assert!(lock_exists(&repo));
}
