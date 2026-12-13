// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{DEBUG, SCRIPTS, absolute, declaration, quiet_workspace, refused, try_record};

use super::super::{own_units, unit};

#[test]
fn a_declaration_overlapping_a_builtin_target_profile_is_refused() {
    let triple = "riscv64gc-unknown-linux-gnu";
    for entry in [format!("{triple}/debug"), format!("{triple}/debug/deps")] {
        let repo = quiet_workspace();
        own_units(&repo, DEBUG, SCRIPTS);
        unit(
            &repo,
            &format!("rust/target/{triple}/debug/deps/lib-f00000000000000d.d"),
            &format!("x.d: {}\n", absolute(&repo, "rust/lib/src/lib.rs")),
        );
        unit(&repo, &format!("rust/target/{triple}/CACHEDIR.TAG"), "");
        declaration(&repo, &format!("\"{entry}\""));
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
