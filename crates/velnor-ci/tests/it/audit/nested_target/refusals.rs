// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{
    DEBUG, NESTED_TARGET, TRIPLE, absolute, declaration, record_test_run, refused, try_record,
    trybuild_tree,
};
use crate::io::Repo;

use super::super::{own_units, unit, workspace_below_the_root};

const BUILD: &str = "debug/build/lib/f00000000000000b";

fn recorded_trybuild() -> Repo {
    let repo = workspace_below_the_root();
    own_units(&repo, DEBUG, &[]);
    declaration(&repo, "\"tests/trybuild\"");
    trybuild_tree(&repo, NESTED_TARGET);
    repo
}

#[test]
fn a_nested_build_script_that_names_the_repository_is_refused() {
    let in_repo = |repo: &Repo| absolute(repo, "rust/lib/src/lib.rs");
    for case in ["rerun-if-changed", "tracked build script"] {
        let repo = recorded_trybuild();
        let named = if case == "rerun-if-changed" {
            {
                let output = format!("{NESTED_TARGET}/{BUILD}/run/stdout");
                unit(
                    &repo,
                    &output,
                    &format!("cargo:rerun-if-changed={}\n", in_repo(&repo)),
                );
                output
            }
        } else {
            {
                let compiled = format!(
                    "{NESTED_TARGET}/{TRIPLE}/{BUILD}/out/build_script_build-f00000000000000b.d"
                );
                unit(
                    &repo,
                    &compiled,
                    &format!("x.d: {}\n", absolute(&repo, "rust/lib/build.rs")),
                );
                compiled
            }
        };
        record_test_run(&repo);

        refused(&repo, &named);
    }
}

#[test]
fn a_nested_dep_info_that_is_not_dep_info_or_reads_outside_the_declared_rules_is_refused() {
    let dep_info = format!(
        "{NESTED_TARGET}/{TRIPLE}/debug/build/lib/f00000000000000c/out/lib-f00000000000000c.d"
    );
    for (text, project) in [
        ("garbage\n".to_owned(), true),
        ("x.d: ../../../../lib/src/lib.rs\n".to_owned(), true),
        ("x.d: /foreign/trybuild/src.rs\n".to_owned(), true),
        ("x.d: main.rs\n".to_owned(), false),
    ] {
        let repo = workspace_below_the_root();
        own_units(&repo, DEBUG, &[]);
        declaration(&repo, "\"tests/trybuild\"");
        super::markers(&repo, NESTED_TARGET);
        if project {
            unit(
                &repo,
                &format!("{NESTED_TARGET}/proj/Cargo.toml"),
                "[package]\n",
            );
        }
        unit(&repo, &dep_info, &text);
        record_test_run(&repo);

        refused(&repo, &dep_info);
    }
}

#[test]
fn a_declaration_overlapping_a_builtin_target_profile_is_refused() {
    let triple = "riscv64gc-unknown-linux-gnu";
    for entry in [format!("{triple}/debug"), format!("{triple}/debug/deps")] {
        let repo = workspace_below_the_root();
        own_units(&repo, DEBUG, &[]);
        unit(
            &repo,
            &format!("rust/target/{triple}/debug/deps/lib-f00000000000000d.d"),
            &format!("x.d: {}\n", absolute(&repo, "rust/lib/src/lib.rs")),
        );
        unit(&repo, &format!("rust/target/{triple}/CACHEDIR.TAG"), "");
        declaration(&repo, &format!("\"{entry}\""));
        // The build wrapper reads the same declaration, so it may refuse first.
        let built = try_record(&repo, "cargo-nextest", &["nextest", "run"], None);
        if built.status.success() {
            refused(&repo, &entry);
        } else {
            assert!(
                String::from_utf8_lossy(&built.stderr).contains(&entry),
                "{built:?}"
            );
        }
    }
}
