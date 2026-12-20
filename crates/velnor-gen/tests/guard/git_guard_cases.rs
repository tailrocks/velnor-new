// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::git_cases::{Case, GUARD_LOAD};

pub(super) const FLAGGED: &[Case] = &[
    (
        "a process spawn in a static of a guard file",
        "mod no_programs;",
        &[
            ("it/no_programs.rs", GUARD_LOAD),
            (
                "guard/git_scan.rs",
                "static S: std::sync::LazyLock<()> = std::sync::LazyLock::new(|| {\n    std::process::Command::new(\"/usr/bin/git\").status().ok();\n});",
            ),
        ],
    ),
    (
        "a raw identifier process path in a guard file",
        "mod no_programs;",
        &[
            ("it/no_programs.rs", GUARD_LOAD),
            ("guard/git_scan.rs", "use std::r#process::r#Command;"),
        ],
    ),
    (
        "a c string git literal outside a constant in a guard file",
        "mod no_programs;",
        &[
            ("it/no_programs.rs", GUARD_LOAD),
            ("guard/git_scan.rs", "fn f() { let _ = c\"git\"; }"),
        ],
    ),
    (
        "a process spawn added to a guard file",
        "mod no_programs;",
        &[
            ("it/no_programs.rs", GUARD_LOAD),
            (
                "guard/git_scan.rs",
                "use std::process::Command;\nfn f() { Command::new(\"git\"); }",
            ),
        ],
    ),
    (
        "a process path in a guard file",
        "mod no_programs;",
        &[
            ("it/no_programs.rs", GUARD_LOAD),
            ("guard/git_scan.rs", "fn f() { std::process::exit(1); }"),
        ],
    ),
    (
        "a git literal outside a constant in a guard file",
        "mod no_programs;",
        &[
            ("it/no_programs.rs", GUARD_LOAD),
            ("guard/git_scan.rs", "fn f() -> &'static str { \"git\" }"),
        ],
    ),
    (
        "a spawn in a file the guard loads",
        "mod no_programs;",
        &[
            ("it/no_programs.rs", GUARD_LOAD),
            ("guard/git_scan.rs", "mod walk;"),
            ("guard/walk.rs", "use std::process::Command;"),
        ],
    ),
    (
        "the guard file loaded by another module",
        "mod other;",
        &[("it/other.rs", GUARD_LOAD), ("guard/git_scan.rs", "")],
    ),
    (
        "a second file outside the tree in the guard's parent",
        "mod no_programs;",
        &[
            (
                "it/no_programs.rs",
                "#[path = \"../guard/git_scan.rs\"]\nmod git_scan;\n#[path = \"../guard/x.rs\"]\nmod x;",
            ),
            ("guard/git_scan.rs", ""),
            ("guard/x.rs", ""),
        ],
    ),
];

pub(super) const CLEAN: &[Case] = &[
    (
        "a git literal in a static of a guard file",
        "mod no_programs;",
        &[
            ("it/no_programs.rs", GUARD_LOAD),
            ("guard/git_scan.rs", "static NAME: &str = \"git\";"),
        ],
    ),
    (
        "the guard loaded by no_programs",
        "mod no_programs;",
        &[
            ("it/no_programs.rs", GUARD_LOAD),
            (
                "guard/git_scan.rs",
                "const TABLE: [&str; 2] = [\"git\", \"/usr/bin/git\"];\nfn f() -> usize { TABLE.len() }",
            ),
        ],
    ),
    (
        "a file the guard loads",
        "mod no_programs;",
        &[
            ("it/no_programs.rs", GUARD_LOAD),
            ("guard/git_scan.rs", "mod walk;"),
            ("guard/walk.rs", "const NAME: &str = \"git\";"),
        ],
    ),
    (
        "a file the guard loads by a path attribute",
        "mod no_programs;",
        &[
            ("it/no_programs.rs", GUARD_LOAD),
            (
                "guard/git_scan.rs",
                "#[path = \"other/walk.rs\"]\nmod walk;",
            ),
            ("guard/other/walk.rs", ""),
        ],
    ),
];
