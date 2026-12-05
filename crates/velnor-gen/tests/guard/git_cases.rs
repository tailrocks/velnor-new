// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

pub(super) type Case = (
    &'static str,
    &'static str,
    &'static [(&'static str, &'static str)],
);

const GUARD_LOAD: &str = "#[path = \"../guard/git_scan.rs\"]\nmod git_scan;";
const SPAWN: &str = "fn f() { Command::new(\"git\"); }";

pub(super) const FLAGGED: &[Case] = &[
    ("a literal program name", SPAWN, &[]),
    (
        "an absolute path",
        r#"fn f() { Command::new("/usr/bin/git"); }"#,
        &[],
    ),
    (
        "a helper call",
        r#"fn f() { git(&dir, &["init"]).unwrap(); }"#,
        &[],
    ),
    ("a helper import", "use crate::io_git::git;", &[]),
    (
        "a helper alias",
        "use crate::io_git as g;\nfn f() { g::command(dir); }",
        &[],
    ),
    (
        "a joined program name",
        r#"fn f() { Command::new(concat!("g", "it")); }"#,
        &[],
    ),
    (
        "a joined absolute path",
        r#"fn f() { Command::new(concat!("/usr/bin/", "git")); }"#,
        &[],
    ),
    (
        "a joined name over several lines",
        "fn f() { Command::new(concat!(\n    \"g\",\n    \"it\",\n)); }",
        &[],
    ),
    (
        "a raw string",
        r##"fn f() { Command::new(r#"git"#); }"##,
        &[],
    ),
    ("a byte string", r#"fn f() { run(b"git"); }"#, &[]),
    (
        "a raw byte string path",
        r#"fn f() { run(br"/usr/bin/git"); }"#,
        &[],
    ),
    (
        "a literal in a macro that is not an argument list",
        r#"fn f() { let v = vec!["git"; 1]; }"#,
        &[],
    ),
    (
        "a module in a folder",
        "mod a;",
        &[("it/a/mod.rs", SPAWN)],
    ),
    (
        "a submodule of a file module",
        "mod a;",
        &[("it/a.rs", "mod b;"), ("it/a/b.rs", SPAWN)],
    ),
    (
        "a module in an inline module",
        "mod a { mod b; }",
        &[("it/a/b.rs", SPAWN)],
    ),
    (
        "a submodule of a path-attributed file module",
        "#[path = \"sub/a.rs\"]\nmod a;",
        &[("it/sub/a.rs", "mod b;"), ("it/sub/b.rs", SPAWN)],
    ),
    (
        "a path attribute separated from an io module by comments and attributes",
        "#[path = \"x.rs\"]\n/// Starts git.\n#[cfg(test)]\n\n// note\n/* note */\npub mod io_x;",
        &[("it/x.rs", SPAWN)],
    ),
    (
        "a nested path in an inline module",
        "mod a { #[path = \"x.rs\"] mod x; }",
        &[("it/a/x.rs", SPAWN)],
    ),
    (
        "an inline module with an outer path",
        "#[path = \"../guard\"]\nmod a { mod y; }",
        &[("guard/y.rs", "")],
    ),
    (
        "a nested path under an inline module with an outer path",
        "#[path = \"../guard\"]\nmod a { #[path = \"x.rs\"] mod x; }",
        &[("guard/x.rs", "")],
    ),
    (
        "a nested path outside the tree",
        "mod a { #[path = \"../../guard/x.rs\"] mod x; }",
        &[("guard/x.rs", "")],
    ),
    (
        "a path outside the tree",
        "#[path = \"../guard/x.rs\"]\nmod x;",
        &[("guard/x.rs", "")],
    ),
    (
        "a path outside the tree on the module line",
        "#[path = \"../guard/x.rs\"] mod io_x;",
        &[("guard/x.rs", "")],
    ),
    (
        "a path above the tests folder",
        "#[path = \"../../x.rs\"]\nmod x;",
        &[],
    ),
    ("an absolute path attribute", "#[path = \"/tmp/x.rs\"]\nmod x;", &[]),
    (
        "a path that climbs out after descending",
        "#[path = \"x/../../y.rs\"]\nmod x;",
        &[],
    ),
    (
        "a folder module reaching above the tree",
        "mod sub;",
        &[
            ("it/sub/mod.rs", "#[path = \"../../guard/x.rs\"]\nmod x;"),
            ("guard/x.rs", ""),
        ],
    ),
    (
        "a path attribute after a raw string with a quote",
        "const S: &str = r#\"a\"b\"#;\n#[path = \"../guard/x.rs\"]\nmod x;",
        &[("guard/x.rs", "")],
    ),
    (
        "a path attribute after a raw string ending in a backslash",
        "const S: &str = r\"\\\";\n#[path = \"../guard/x.rs\"]\nmod x;",
        &[("guard/x.rs", "")],
    ),
    (
        "a path attribute after nested block comments",
        "/* a /* b */ c */ #[path = \"../guard/x.rs\"] mod x;",
        &[("guard/x.rs", "")],
    ),
    ("a path that is not a literal", "#[path = concat!(\"a\", \".rs\")]\nmod x;", &[("it/x.rs", "")]),
    (
        "a cfg_attr path that is not a literal",
        "#[cfg_attr(unix, path = concat!(\"a\", \".rs\"))]\nmod x;",
        &[("it/x.rs", "")],
    ),
    (
        "a cfg_attr path to a file that starts git",
        "#[cfg_attr(unix, path = \"other.rs\")]\nmod x;",
        &[("it/x.rs", ""), ("it/other.rs", SPAWN)],
    ),
    (
        "an included file that starts git",
        "include!(\"list.rs\");",
        &[("it/list.rs", SPAWN)],
    ),
    (
        "an included file that loads a file outside the tree",
        "include!(\"list.rs\");",
        &[
            ("it/list.rs", "#[path = \"../guard/x.rs\"]\nmod x;"),
            ("guard/x.rs", ""),
        ],
    ),
    (
        "an include that is not a literal",
        "include!(concat!(\"a\", \".rs\"));",
        &[],
    ),
    ("a module with no file", "mod a;", &[]),
    (
        "a file that does not parse",
        "mod a;",
        &[("it/a.rs", "fn {")],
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
    (
        "an io module path-loaded from outside the tree",
        "mod no_programs;",
        &[
            ("it/no_programs.rs", "#[path = \"../guard/io_x.rs\"]\nmod io_x;"),
            ("guard/io_x.rs", SPAWN),
        ],
    ),
];

pub(super) const CLEAN: &[Case] = &[
    (
        "io module declarations",
        "mod io_git;\nmod io_freshness;\n",
        &[("it/io_git.rs", SPAWN), ("it/io_freshness.rs", SPAWN)],
    ),
    (
        "a folder of an io module",
        "mod io_dir;",
        &[("it/io_dir/mod.rs", "mod inner;"), ("it/io_dir/inner.rs", SPAWN)],
    ),
    (
        "an io file loaded under another name",
        "#[path = \"io_x.rs\"]\nmod x;",
        &[("it/io_x.rs", SPAWN)],
    ),
    (
        "longer names",
        "fn f() { digit(1); forgit(2); plain_git(3); }",
        &[],
    ),
    ("a dot git path", r#"fn f() { root.join(".git"); }"#, &[]),
    (
        "a remote url",
        r#"fn f() { url("https://github.com/alice/app.git"); }"#,
        &[],
    ),
    (
        "a joined path that is not git",
        r#"fn f() { concat!(env!("CARGO_MANIFEST_DIR"), "/.."); }"#,
        &[],
    ),
    (
        "a doc comment naming a path",
        "/// Runs /usr/bin/git.\nfn f() {}",
        &[],
    ),
    (
        "a path attribute in the tree",
        "#[path = \"x/y.rs\"]\nmod x;",
        &[("it/x/y.rs", "")],
    ),
    (
        "a folder module reaching a sibling folder",
        "mod sub;",
        &[
            ("it/sub/mod.rs", "#[path = \"../b/c.rs\"]\nmod c;"),
            ("it/b/c.rs", ""),
        ],
    ),
    (
        "a path attribute inside a string",
        "const S: &str = \"#[path = \\\"../x.rs\\\"]\\nmod x;\";",
        &[],
    ),
    (
        "an attribute that only mentions a path",
        "#[doc = \"path = ../x.rs\"]\nmod x;",
        &[("it/x.rs", "")],
    ),
    (
        "a module commented out by nested comments",
        "/* /* */ #[path = \"../guard/x.rs\"] mod x; */",
        &[],
    ),
    (
        "a cfg_attr path with both files",
        "#[cfg_attr(unix, path = \"other.rs\")]\nmod x;",
        &[("it/x.rs", ""), ("it/other.rs", "")],
    ),
    (
        "an included file that does nothing",
        "include!(\"list.rs\");",
        &[("it/list.rs", "mod a;"), ("it/a.rs", "")],
    ),
    (
        "a file that is not compiled",
        "mod a;",
        &[("it/a.rs", ""), ("it/b.rs", SPAWN)],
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
            ("guard/git_scan.rs", "#[path = \"other/walk.rs\"]\nmod walk;"),
            ("guard/other/walk.rs", ""),
        ],
    ),
    (
        "a nested path climbing out of an inline module's folder inside the tree",
        "mod a { #[path = \"../x.rs\"] mod x; }",
        &[("it/x.rs", "")],
    ),
    (
        "an inline module with a path inside the tree",
        "#[path = \"x\"]\nmod a { mod y; }",
        &[("it/x/y.rs", "")],
    ),
];
