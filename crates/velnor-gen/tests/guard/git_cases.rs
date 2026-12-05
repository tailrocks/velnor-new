// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

pub(super) type Case = (
    &'static str,
    &'static str,
    &'static [(&'static str, &'static str)],
);

pub(super) const GUARD_LOAD: &str = "#[path = \"../guard/git_scan.rs\"]\nmod git_scan;";
pub(super) const SPAWN: &str = "fn f() { Command::new(\"git\"); }";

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
        "a second cfg_attr path outside the tree",
        "#[cfg_attr(windows, path = \"a.rs\")]\n#[cfg_attr(not(windows), path = \"../guard/b.rs\")]\nmod plat;",
        &[("it/a.rs", ""), ("guard/b.rs", "")],
    ),
    (
        "a second cfg_attr path to a file that starts git",
        "#[cfg_attr(windows, path = \"a.rs\")]\n#[cfg_attr(not(windows), path = \"b.rs\")]\nmod plat;",
        &[("it/a.rs", ""), ("it/b.rs", SPAWN)],
    ),
    (
        "an inline module with two cfg_attr paths",
        "#[cfg_attr(windows, path = \"a\")]\n#[cfg_attr(not(windows), path = \"b\")]\nmod m { mod y; }",
        &[("it/a/y.rs", ""), ("it/b/y.rs", SPAWN)],
    ),
    (
        "a raw identifier helper import",
        "use crate::r#io_git::git;",
        &[],
    ),
    ("a raw identifier helper call", "fn f() { r#git(&dir); }", &[]),
    ("a c string", "fn f() { run(c\"git\"); }", &[]),
    (
        "a macro that expands to a path-attributed module",
        "macro_rules! load {\n    () => {\n        #[path = \"../guard/x.rs\"]\n        mod x;\n    };\n}\nload!();",
        &[("guard/x.rs", "")],
    ),
    (
        "a macro call that carries a path-attributed module",
        "pass! { #[path = \"../guard/x.rs\"] mod x; }",
        &[("guard/x.rs", "")],
    ),
    (
        "a macro call that carries a public path-attributed module",
        "q! { #[path = \"../guard/x.rs\"] pub mod x; }",
        &[("guard/x.rs", "")],
    ),
    (
        "a macro call that carries a file module",
        "pass! { mod x; }",
        &[("it/x.rs", "")],
    ),
    (
        "a macro call that includes a file",
        "fn f() { pass!(include!(\"a.rs\")); }",
        &[("it/a.rs", "")],
    ),
    (
        "a macro called through the helper module path",
        "fn f() { crate::io_git::run!(dir); }",
        &[],
    ),
    (
        "an included expression that starts git",
        "fn f() { let n = include!(\"value.rs\"); }",
        &[("it/value.rs", "{ Command::new(\"git\"); 1 }")],
    ),
    (
        "a module in an included file in a folder",
        "include!(\"sub/list.rs\");",
        &[("it/sub/list.rs", "mod child;"), ("it/sub/child.rs", SPAWN)],
    ),
    (
        "a macro that declares a file module",
        "macro_rules! load { ($n:ident) => { mod $n; }; }",
        &[],
    ),
    (
        "a macro that includes a file",
        "macro_rules! load { () => { include!(\"a.rs\"); }; }",
        &[("it/a.rs", "")],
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
        "a macro that declares an inline module",
        "macro_rules! per_shape {\n    ($($check:ident),*) => {\n        $(\n            mod $check {\n                #[test]\n                fn lane() {}\n            }\n        )*\n    };\n}\nper_shape!(a, b);",
        &[],
    ),
    (
        "a macro call that carries an inline module",
        "pass! { mod x { fn f() {} } }",
        &[],
    ),
    (
        "macro calls that use a variable named path",
        "fn f() { assert!(path.exists(), \"{}\", path.display()); assert!(path == other); }",
        &[],
    ),
    (
        "an included expression",
        "fn f() { let n = include!(\"value.rs\"); }",
        &[("it/value.rs", "1 + 2")],
    ),
    (
        "a module in an included file resolves in the included file's folder",
        "include!(\"sub/list.rs\");",
        &[
            ("it/sub/list.rs", "mod child;"),
            ("it/sub/child.rs", ""),
            ("it/child.rs", SPAWN),
        ],
    ),
    (
        "a raw identifier io module",
        "mod r#io_x;",
        &[("it/io_x.rs", SPAWN)],
    ),
    (
        "two cfg_attr paths inside the tree",
        "#[cfg_attr(windows, path = \"a.rs\")]\n#[cfg_attr(not(windows), path = \"b.rs\")]\nmod plat;",
        &[("it/a.rs", ""), ("it/b.rs", "")],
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
