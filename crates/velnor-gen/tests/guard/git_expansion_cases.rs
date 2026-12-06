// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::git_cases::{Case, SPAWN};

pub(super) const FLAGGED: &[Case] = &[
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
        "a raw literal with a quote before a path-attributed module in a macro call",
        "lit! { r#\"a\"b\"# #[path = \"../guard/x.rs\"] mod x; }",
        &[("guard/x.rs", "")],
    ),
    (
        "a cfg_attr path and the default file reaching one file by two folders",
        "#[cfg_attr(windows, path = \"plat.rs\")]\nmod plat;",
        &[
            ("it/plat.rs", "mod child;"),
            ("it/child.rs", ""),
            ("it/plat/child.rs", SPAWN),
        ],
    ),
];

pub(super) const CLEAN: &[Case] = &[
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
        "a raw literal that names mod inside a macro call",
        "fn f() { assert_eq!(a, r#\"<a href=\"mod\">\"#); }",
        &[],
    ),
];
