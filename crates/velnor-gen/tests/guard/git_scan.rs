// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::{Path, PathBuf};

pub(super) const HIDDEN_BY_THE_WRAPPER: [&str; 3] = ["git", "cargo", "sh"];

const FLAGGED: [(&str, &str); 10] = [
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
        "#[path = \"../guard/x.rs\"]\nmod x;",
    ),
];

fn is_io_module(path: &Path) -> bool {
    path.components().any(|part| {
        let name = part.as_os_str().to_string_lossy();
        let stem = name.strip_suffix(".rs").unwrap_or(&name);
        stem == "io" || stem.starts_with("io_")
    })
}

fn declares_io_module(line: &str) -> bool {
    line.strip_prefix("mod io_")
        .is_some_and(|rest| rest.ends_with(';'))
}

fn loads_io_module_from_a_path(text: &str) -> bool {
    let mut previous = "";
    for line in text.lines() {
        if line.contains("mod io_")
            && (line.contains("#[path") || previous.trim_start().starts_with("#[path"))
        {
            return true;
        }
        previous = line;
    }
    false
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

fn names_git(source: &str) -> bool {
    if loads_io_module_from_a_path(source) {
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
        .filter(|(_, source)| !names_git(source))
        .map(|(case, _)| *case)
        .collect();
    let wrong: Vec<&str> = CLEAN
        .iter()
        .filter(|(_, source)| names_git(source))
        .map(|(case, _)| *case)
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
        if !is_io_module(relative) && names_git(&fs::read_to_string(&file)?) {
            offenders.push(relative.display().to_string());
        }
    }
    assert!(
        offenders.is_empty(),
        "tests start git outside an io_ module: {offenders:?}"
    );
    Ok(())
}
