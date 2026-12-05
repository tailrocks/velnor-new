// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{FLAT, PINNED, decision, merge, world_over};

fn edited(name: &str, config: Option<&str>) -> String {
    let repo = world_over(name, FLAT, PINNED, |repo| {
        if let Some(config) = config {
            repo.write_unstaged(".cargo/config.toml", config);
        }
    });
    merge(&repo, |repo| repo.write("docs/goals.md", "goals\nmore\n"));
    decision(&repo)
}

#[test]
fn an_in_place_edit_of_a_file_the_rustflags_read_runs_the_generated_check() {
    let reads = "[build]\nrustflags = [\"-Clink-arg=-Wl,-T,docs/goals.md\"]\n";
    assert_eq!(edited("gc-rustflags", Some(reads)), "run");
    let underscored = "[build]\nrustflags = [\"-Clink_arg=-Wl,-T,docs/goals.md\"]\n";
    assert_eq!(edited("gc-rustflags-underscore", Some(underscored)), "run");
    let quiet = "[build]\nrustflags = [\"-Ctarget-feature=+crt-static\"]\n";
    assert_eq!(edited("gc-rustflags-quiet", Some(quiet)), "skip");
    assert_eq!(edited("gc-rustflags-none", None), "skip");
}
