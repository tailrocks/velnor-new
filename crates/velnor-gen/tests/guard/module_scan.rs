// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::{Component, Path};

const OUTSIDE_THE_TREE_ALLOWED: (&str, &str) = ("no_programs.rs", "../guard/git_scan.rs");

enum PathTarget {
    Literal(String),
    Unreadable,
}

struct ModuleFile {
    name: String,
    path: Option<PathTarget>,
}

fn is_io_name(stem: &str) -> bool {
    stem == "io" || stem.starts_with("io_")
}

pub(super) fn is_io_module(path: &Path) -> bool {
    path.components().any(|part| {
        let name = part.as_os_str().to_string_lossy();
        is_io_name(name.strip_suffix(".rs").unwrap_or(&name))
    })
}

fn string_end(text: &str) -> usize {
    let mut characters = text.char_indices().skip(1);
    while let Some((at, character)) = characters.next() {
        match character {
            '\\' => {
                characters.next();
            }
            '"' => return at + 1,
            _ => {}
        }
    }
    text.len()
}

fn char_literal_length(text: &str) -> Option<usize> {
    let body = text.strip_prefix('\'')?;
    let first = body.chars().next()?;
    if first == '\\' {
        body.get(2..)?.find('\'').map(|close| close + 4)
    } else {
        body[first.len_utf8()..]
            .starts_with('\'')
            .then_some(first.len_utf8() + 2)
    }
}

fn semicolon_items(source: &str) -> Vec<String> {
    let mut items = Vec::new();
    let mut current = String::new();
    let mut rest = source;
    while let Some(character) = rest.chars().next() {
        if rest.starts_with("//") {
            rest = &rest[rest.find('\n').unwrap_or(rest.len())..];
        } else if rest.starts_with("/*") {
            rest = rest[2..].split_once("*/").map_or("", |(_, after)| after);
            current.push(' ');
        } else if character == '"' {
            let end = string_end(rest);
            current.push_str(&rest[..end]);
            rest = &rest[end..];
        } else if let Some(length) = char_literal_length(rest) {
            rest = &rest[length..];
        } else {
            match character {
                ';' => items.push(std::mem::take(&mut current)),
                '{' | '}' => current.clear(),
                _ => current.push(character),
            }
            rest = &rest[character.len_utf8()..];
        }
    }
    items
}

fn attribute_length(text: &str) -> usize {
    let mut depth = 0_usize;
    let mut at = 0;
    while let Some(character) = text[at..].chars().next() {
        match character {
            '"' => {
                at += string_end(&text[at..]);
                continue;
            }
            '[' => depth += 1,
            ']' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return at + 1;
                }
            }
            _ => {}
        }
        at += character.len_utf8();
    }
    text.len()
}

fn path_target(attribute: &str) -> Option<PathTarget> {
    let mut before = ' ';
    let mut at = 0;
    while let Some(character) = attribute[at..].chars().next() {
        let rest = &attribute[at..];
        if character == '"' {
            at += string_end(rest);
            before = '"';
            continue;
        }
        if rest.starts_with("path")
            && !(before.is_alphanumeric() || before == '_')
            && let Some(value) = rest["path".len()..].trim_start().strip_prefix('=')
        {
            let literal = value
                .trim_start()
                .strip_prefix('"')
                .and_then(|text| text.split_once('"'));
            return Some(match literal {
                Some((target, _)) => PathTarget::Literal(target.to_string()),
                None => PathTarget::Unreadable,
            });
        }
        before = character;
        at += character.len_utf8();
    }
    None
}

fn module_file(item: &str) -> Option<ModuleFile> {
    let mut rest = item.trim_start();
    let mut path = None;
    while rest.starts_with("#[") {
        let length = attribute_length(rest);
        path = path.or_else(|| path_target(&rest[..length]));
        rest = rest[length..].trim_start();
    }
    if let Some(after) = rest.strip_prefix("pub") {
        let after = after.trim_start();
        rest = if after.starts_with('(') {
            after.split_once(')').map_or("", |(_, tail)| tail)
        } else {
            after
        }
        .trim_start();
    }
    let name = rest
        .strip_prefix("mod")
        .filter(|after| after.starts_with(char::is_whitespace))?
        .trim();
    (!name.is_empty() && name.chars().all(|part| part.is_alphanumeric() || part == '_'))
        .then(|| ModuleFile {
            name: name.to_string(),
            path,
        })
}

fn leaves_the_tree(file: &Path, target: &str) -> bool {
    let mut depth = file
        .parent()
        .map_or(0, |parent| parent.components().count());
    for part in Path::new(target).components() {
        match part {
            Component::Normal(_) => depth += 1,
            Component::ParentDir => match depth.checked_sub(1) {
                Some(up) => depth = up,
                None => return true,
            },
            Component::CurDir => {}
            Component::RootDir | Component::Prefix(_) => return true,
        }
    }
    false
}

pub(super) fn loads_an_unscanned_module(file: &Path, source: &str) -> bool {
    semicolon_items(source)
        .iter()
        .filter_map(|item| module_file(item))
        .any(|module| match module.path {
            None => false,
            Some(PathTarget::Unreadable) => true,
            Some(PathTarget::Literal(target)) => {
                is_io_name(&module.name)
                    || is_io_module(Path::new(&target))
                    || (leaves_the_tree(file, &target)
                        && (file, target.as_str())
                            != (
                                Path::new(OUTSIDE_THE_TREE_ALLOWED.0),
                                OUTSIDE_THE_TREE_ALLOWED.1,
                            ))
            }
        })
}
