// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::path::Path;

use velnor_model::{RepoPath, RepoView};

use super::tokens::Token;

mod attributes;

use self::attributes::ModulePaths;

const DIRECTORY_LIMIT: usize = 256;

#[derive(Clone, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) struct ModuleFile {
    pub(crate) path: RepoPath,
    flat: bool,
}

#[derive(Default)]
pub(crate) struct ModuleChildren {
    pub(crate) files: Vec<(ModuleFile, bool)>,
    pub(crate) unresolved: bool,
}

pub(crate) struct ModuleWalk<T> {
    pending: Vec<(ModuleFile, T)>,
    inferred: Vec<(ModuleFile, T)>,
    reached: BTreeSet<RepoPath>,
    visited: BTreeSet<(ModuleFile, T)>,
}

impl<T: Copy + Ord> ModuleWalk<T> {
    pub(crate) fn new<'a>(seeds: impl Iterator<Item = (&'a RepoPath, bool, T)>) -> Self {
        let mut walk = Self {
            pending: Vec::new(),
            inferred: Vec::new(),
            reached: BTreeSet::new(),
            visited: BTreeSet::new(),
        };
        for (path, target, value) in seeds {
            let seed = (ModuleFile::inferred(path, target), value);
            if target {
                walk.pending.push(seed);
            } else {
                walk.inferred.push(seed);
            }
        }
        walk
    }

    pub(crate) fn next(&mut self) -> Option<(ModuleFile, T)> {
        loop {
            let (file, value) = if let Some(next) = self.pending.pop() {
                next
            } else {
                let (file, value) = self.inferred.pop()?;
                if self.reached.contains(&file.path) {
                    continue;
                }
                (file, value)
            };
            if self.visited.insert((file.clone(), value)) {
                self.reached.insert(file.path.clone());
                return Some((file, value));
            }
        }
    }

    pub(crate) fn extend(&mut self, children: impl IntoIterator<Item = (ModuleFile, T)>) {
        self.pending.extend(children);
    }
}

impl ModuleFile {
    pub(crate) fn inferred(path: &RepoPath, is_target: bool) -> Self {
        Self {
            path: path.clone(),
            flat: !is_target
                && Path::new(path.as_str())
                    .file_name()
                    .is_some_and(|name| name != "mod.rs"),
        }
    }

    pub(crate) fn children(
        &self,
        tokens: &[Token<'_>],
        mut resolve: impl FnMut(&[&str], &str) -> Option<RepoPath>,
    ) -> ModuleChildren {
        let directory = directory_of(&self.path);
        let mut conventional = directory.clone();
        if self.flat
            && let Some(stem) = Path::new(self.path.as_str())
                .file_stem()
                .and_then(|stem| stem.to_str())
        {
            conventional.push(stem);
        }
        let mut scopes = vec![Scope {
            directories: vec![Directory {
                explicit: directory,
                conventional,
                conditional: false,
            }],
            depth: 0,
        }];
        let mut children = ModuleChildren::default();
        let mut depth = 0;
        let mut resume = 0;
        for (at, token) in tokens.iter().enumerate() {
            if at < resume {
                continue;
            }
            match token {
                Token::Punct('!') => {
                    if let Some(end) = after_macro(tokens, at) {
                        children.unresolved |= declares_file_module(&tokens[at + 1..end]);
                        resume = end;
                    }
                }
                Token::Ident("mod") => {
                    let Some((name, delimiter)) = declaration(&tokens[at + 1..]) else {
                        continue;
                    };
                    let Some(scope) = scopes.last() else {
                        continue;
                    };
                    let paths = ModulePaths::of(&tokens[..at]);
                    children.unresolved |=
                        paths.explicit.iter().any(|path| !relative_literal(path));
                    if delimiter == '{' {
                        let directories =
                            inline_directories(scope, name, &paths).unwrap_or_else(|| {
                                children.unresolved = true;
                                Vec::new()
                            });
                        scopes.push(Scope {
                            directories,
                            depth: depth + 1,
                        });
                    } else {
                        children.files.extend(
                            scope
                                .directories
                                .iter()
                                .flat_map(|directory| directory.files(name, &paths, &mut resolve)),
                        );
                    }
                }
                Token::Punct('{') => depth += 1,
                Token::Punct('}') => {
                    if scopes.len() > 1 && scopes.last().is_some_and(|scope| scope.depth == depth) {
                        scopes.pop();
                    }
                    depth = depth.saturating_sub(1);
                }
                _ => {}
            }
        }
        children
    }
}

struct Scope<'a> {
    directories: Vec<Directory<'a>>,
    depth: usize,
}

#[derive(Eq, Ord, PartialEq, PartialOrd)]
struct Directory<'a> {
    explicit: Vec<&'a str>,
    conventional: Vec<&'a str>,
    conditional: bool,
}

fn inline_directories<'a>(
    scope: &Scope<'a>,
    name: &'a str,
    paths: &ModulePaths<'a>,
) -> Option<Vec<Directory<'a>>> {
    let mut unique = BTreeSet::new();
    for directory in scope
        .directories
        .iter()
        .flat_map(|directory| directory.inline(name, paths))
    {
        unique.insert(directory);
        if unique.len() > DIRECTORY_LIMIT {
            return None;
        }
    }
    Some(unique.into_iter().collect())
}

impl<'a> Directory<'a> {
    fn inline(&self, name: &'a str, paths: &ModulePaths<'a>) -> Vec<Self> {
        let mut directories: Vec<_> = paths
            .explicit
            .iter()
            .copied()
            .filter(|path| relative_literal(path))
            .map(|path| {
                self.explicit
                    .iter()
                    .copied()
                    .chain(path.split('/'))
                    .collect()
            })
            .collect();
        if paths.conventional {
            directories.push(self.conventional.iter().copied().chain([name]).collect());
        }
        directories
            .into_iter()
            .map(|directory: Vec<_>| Self {
                explicit: directory.clone(),
                conventional: directory,
                conditional: self.conditional || paths.conditional,
            })
            .collect()
    }

    fn files(
        &self,
        name: &str,
        paths: &ModulePaths<'_>,
        mut resolve: impl FnMut(&[&str], &str) -> Option<RepoPath>,
    ) -> Vec<(ModuleFile, bool)> {
        let certain = !self.conditional && !paths.conditional;
        let mut files: Vec<_> = paths
            .explicit
            .iter()
            .filter_map(|path| resolve(&self.explicit, path))
            .map(|path| (ModuleFile { path, flat: false }, certain))
            .collect();
        if paths.conventional {
            files.extend(
                resolve(&self.conventional, &format!("{name}.rs"))
                    .map(|path| (ModuleFile { path, flat: true }, certain)),
            );
            files.extend(
                resolve(&self.conventional, &format!("{name}/mod.rs"))
                    .map(|path| (ModuleFile { path, flat: false }, certain)),
            );
        }
        files
    }
}

fn after_macro(tokens: &[Token<'_>], bang: usize) -> Option<usize> {
    let (opening, after) = match (&tokens[..bang], &tokens[bang + 1..]) {
        ([.., Token::Ident("macro_rules")], [Token::Ident(_), group @ ..]) => (bang + 2, group),
        ([.., Token::Ident(_)], group) => (bang + 1, group),
        _ => return None,
    };
    let (Token::Punct(open), _) = after.split_first()? else {
        return None;
    };
    let close = match open {
        '(' => ')',
        '[' => ']',
        '{' => '}',
        _ => return None,
    };
    let mut depth = 0;
    for (at, token) in after.iter().enumerate() {
        match token {
            Token::Punct(punct) if punct == open => depth += 1,
            Token::Punct(punct) if *punct == close => {
                depth -= 1;
                if depth == 0 {
                    return Some(opening + at + 1);
                }
            }
            _ => {}
        }
    }
    None
}

fn declaration<'a>(after: &[Token<'a>]) -> Option<(&'a str, char)> {
    match after {
        [
            Token::Ident(name),
            Token::Punct(delimiter @ (';' | '{')),
            ..,
        ] => Some((name, *delimiter)),
        _ => None,
    }
}

pub(crate) fn declares_file_module(tokens: &[Token<'_>]) -> bool {
    tokens.iter().enumerate().any(|(at, token)| {
        matches!(token, Token::Ident("mod"))
            && matches!(
                &tokens[at + 1..],
                [Token::Ident(_), Token::Punct(';' | '$'), ..]
                    | [
                        Token::Punct('$'),
                        Token::Ident(_),
                        Token::Punct(';' | '$'),
                        ..
                    ]
            )
    })
}

pub(crate) fn directory_of(file: &RepoPath) -> Vec<&str> {
    let mut parts: Vec<&str> = file.as_str().split('/').collect();
    parts.pop();
    parts
}

pub(crate) fn relative_path(
    base: &[&str],
    literal: &str,
    mut allowed: impl FnMut(&[&str]) -> bool,
) -> Option<RepoPath> {
    if !relative_literal(literal) {
        return None;
    }
    let mut parts = Vec::new();
    for part in base.iter().copied().chain(literal.split('/')) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            other => parts.push(other),
        }
        if !parts.is_empty() && !allowed(&parts) {
            return None;
        }
    }
    RepoPath::new(parts.join("/")).ok()
}

fn relative_literal(literal: &str) -> bool {
    !literal.starts_with('/') && !literal.contains('\\')
}

pub(crate) fn resolve_tracked(
    view: &RepoView,
    base: &[&str],
    literal: &str,
    on_unresolved: impl FnOnce(),
) -> Option<RepoPath> {
    let path = relative_path(base, literal, |parts| {
        (view.symlinks.is_empty() && view.gitlinks.is_empty())
            || RepoPath::new(parts.join("/")).is_ok_and(|prefix| {
                !view.symlinks.contains(&prefix) && !view.gitlinks.contains(&prefix)
            })
    });
    if path.is_none() {
        on_unresolved();
    }
    path.filter(|path| view.tracked_paths.contains(path))
}
