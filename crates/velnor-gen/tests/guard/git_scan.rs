// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::{Path, PathBuf};

mod module_scan;

use module_scan::{is_io_module, loads_an_unscanned_module};

pub(super) const HIDDEN_BY_THE_WRAPPER: [&str; 3] = ["git", "cargo", "sh"];

const FLAGGED: [(&str, &str); 19] = [
    ("a literal program name", r#"Command::new("git")"#),
    ("an absolute path", r#"Command::new("/usr/bin/git")"#),
    ("a helper call", "git(&dir, &[\"init\"])?;"),
    ("a helper import", "use crate::io_git::git;"),
    (
        "a helper alias",
        "use crate::io_git as g;\nfn f() { g::command(dir); }",
    ),
    ("a joined program name", r#"Command::new(concat!("g", "it"))"#),
    (
        "a joined absolute path",
        r#"Command::new(concat!("/usr/bin/", "git"))"#,
    ),
    (
        "a joined name over several lines",
        "Command::new(concat!(\n    \"g\",\n    \"it\",\n))",
    ),
    (
        "a path-attributed module on one line",
        "#[path = \"../guard/x.rs\"] mod io_x;",
    ),
    (
        "a path-attributed module on the next line",
        "#[path = \"../guard/x.rs\"]\nmod io_x;",
    ),
    (
        "a path attribute separated from an io module by a doc comment",
        "#[path = \"x.rs\"]\n/// Starts git.\nmod io_x;",
    ),
    (
        "a path attribute separated from an io module by an attribute",
        "#[path = \"x.rs\"]\n#[cfg(test)]\nmod io_x;",
    ),
    (
        "a path attribute separated from an io module by a line comment",
        "#[path = \"x.rs\"]\n// note\nmod io_x;",
    ),
    (
        "a path attribute separated from an io module by a block comment",
        "#[path = \"x.rs\"]\n/* note */\nmod io_x;",
    ),
    (
        "a path attribute separated from an io module by a blank line",
        "#[path = \"x.rs\"]\n\nmod io_x;",
    ),
    (
        "a path attribute above a cfg over several lines",
        "#[path = \"x.rs\"]\n#[cfg(all(\n    test,\n    unix\n))]\nmod io_x;",
    ),
    (
        "a public io module after a blank line",
        "#[path = \"x.rs\"]\n\npub mod io_x;",
    ),
    (
        "a path inside cfg_attr",
        "#[cfg_attr(unix, path = \"x.rs\")]\nmod io_x;",
    ),
    (
        "an io file loaded under another name",
        "#[path = \"io_x.rs\"]\nmod x;",
    ),
];

const FLAGGED_AT: [(&str, &str, &str); 10] = [
    (
        "a non-io module loading a file outside the tree",
        "a.rs",
        "#[path = \"../guard/x.rs\"]\nmod x;",
    ),
    (
        "a separated path attribute outside the tree",
        "a.rs",
        "#[path = \"../guard/x.rs\"]\n/// docs\n#[cfg(test)]\n\nmod x;",
    ),
    (
        "a file in a folder reaching above the tree",
        "sub/a.rs",
        "#[path = \"../../guard/x.rs\"]\nmod x;",
    ),
    (
        "an absolute path",
        "a.rs",
        "#[path = \"/tmp/x.rs\"]\nmod x;",
    ),
    (
        "a path that climbs out after descending",
        "a.rs",
        "#[path = \"x/../../y.rs\"]\nmod x;",
    ),
    (
        "a cfg_attr path outside the tree",
        "a.rs",
        "#[cfg_attr(unix, path = \"../guard/x.rs\")]\nmod x;",
    ),
    (
        "a path that is not a literal",
        "a.rs",
        "#[path = concat!(\"../guard/\", \"x.rs\")]\nmod x;",
    ),
    (
        "a path attribute after a quote character",
        "a.rs",
        "let quote = '\"';\n#[path = \"../guard/x.rs\"]\nmod x;",
    ),
    (
        "the guard target loaded by another file",
        "other.rs",
        "#[path = \"../guard/git_scan.rs\"]\nmod git_scan;",
    ),
    (
        "the allowed file loading a second file outside the tree",
        "no_programs.rs",
        "#[path = \"../guard/git_scan.rs\"]\nmod git_scan;\n#[path = \"../guard/x.rs\"]\nmod x;",
    ),
];

const CLEAN: [(&str, &str); 6] = [
    ("module declarations", "mod io_git;\nmod io_freshness;\n"),
    ("longer names", "digit(1);\nforgit(2);\nplain_git(3);"),
    ("a dot git path", r#"root.join(".git")"#),
    ("a remote url", r#""https://github.com/alice/app.git""#),
    (
        "a joined path that is not git",
        r#"concat!(env!("CARGO_MANIFEST_DIR"), "/..")"#,
    ),
    (
        "a path-attributed module that is not an io module",
        "#[path = \"x/y.rs\"]\nmod x;",
    ),
];

const CLEAN_AT: [(&str, &str, &str); 5] = [
    (
        "the guard module in no_programs.rs",
        "no_programs.rs",
        "#[path = \"../guard/git_scan.rs\"]\nmod git_scan;",
    ),
    (
        "a file in a folder reaching a sibling folder",
        "sub/a.rs",
        "#[path = \"../b/c.rs\"]\nmod c;",
    ),
    (
        "a path attribute inside a string",
        "a.rs",
        r##"("a/lib.rs", "#[path = \"../x.rs\"]\nmod x;\n")"##,
    ),
    (
        "an attribute that only mentions a path",
        "a.rs",
        "#[doc = \"path = ../x.rs\"]\nmod x;",
    ),
    (
        "a path followed by a comment",
        "a.rs",
        "#[path = \"x.rs\"] // ../guard/x.rs\nmod x;",
    ),
];

fn declares_io_module(line: &str) -> bool {
    line.strip_prefix("mod io_")
        .is_some_and(|rest| rest.ends_with(';'))
}

fn joins_to_git(text: &str) -> bool {
    text.match_indices("concat!(").any(|(at, marker)| {
        let mut depth = 1_usize;
        let mut joined = String::new();
        let mut characters = text[at + marker.len()..].chars();
        while let Some(character) = characters.next() {
            match character {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                '"' => joined.extend(characters.by_ref().take_while(|inside| *inside != '"')),
                _ => {}
            }
        }
        joined == "git" || joined.ends_with("/git")
    })
}

fn names_git(file: &Path, source: &str) -> bool {
    if loads_an_unscanned_module(file, source) {
        return true;
    }
    let text = source
        .lines()
        .filter(|line| !declares_io_module(line))
        .collect::<Vec<_>>()
        .join("\n");
    text.contains("io_git")
        || text.contains("\"git\"")
        || text.contains("/git\"")
        || text.match_indices("git(").any(|(at, _)| {
            !text[..at].ends_with(|before: char| before.is_alphanumeric() || before == '_')
        })
        || joins_to_git(&text)
}

fn sources(directory: &Path, found: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in fs::read_dir(directory)? {
        let path = entry?.path();
        if path.is_dir() {
            sources(&path, found)?;
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            found.push(path);
        }
    }
    Ok(())
}

#[test]
fn the_predicate_flags_every_way_to_name_git_and_nothing_else() {
    let missed: Vec<&str> = FLAGGED
        .iter()
        .map(|(case, source)| (*case, "a.rs", *source))
        .chain(FLAGGED_AT)
        .filter(|(_, file, source)| !names_git(Path::new(file), source))
        .map(|(case, _, _)| case)
        .collect();
    let wrong: Vec<&str> = CLEAN
        .iter()
        .map(|(case, source)| (*case, "a.rs", *source))
        .chain(CLEAN_AT)
        .filter(|(_, file, source)| names_git(Path::new(file), source))
        .map(|(case, _, _)| case)
        .collect();
    assert!(missed.is_empty(), "not flagged: {missed:?}");
    assert!(wrong.is_empty(), "flagged: {wrong:?}");
}

#[test]
fn only_io_test_modules_start_git() -> Result<(), Box<dyn std::error::Error>> {
    let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/it");
    let mut files = Vec::new();
    sources(&tests, &mut files)?;
    assert!(files.contains(&tests.join("io_git.rs")), "{files:?}");
    let mut offenders = Vec::new();
    for file in files {
        let relative = file.strip_prefix(&tests)?;
        if !is_io_module(relative) && names_git(relative, &fs::read_to_string(&file)?) {
            offenders.push(relative.display().to_string());
        }
    }
    assert!(
        offenders.is_empty(),
        "tests start git outside an io_ module: {offenders:?}"
    );
    Ok(())
}
