// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::path::Path;

use velnor_model::{RepoPath, RepoView};

use super::tokens::Token;

#[derive(Clone, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) struct ModuleFile {
    pub(crate) path: RepoPath,
    flat: bool,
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
        resolve: impl Fn(&[&str], &str) -> Option<RepoPath>,
    ) -> Vec<Self> {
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
            explicit: directory,
            conventional,
            depth: 0,
            outside: false,
        }];
        let mut children = Vec::new();
        let mut depth = 0;
        let mut resume = 0;
        for (at, token) in tokens.iter().enumerate() {
            if at < resume {
                continue;
            }
            match token {
                Token::Punct('!') => {
                    resume = after_macro(tokens, at).unwrap_or(at + 1);
                }
                Token::Ident("mod") => {
                    let Some((name, delimiter)) = declaration(&tokens[at + 1..]) else {
                        continue;
                    };
                    let Some(scope) = scopes.last().filter(|scope| !scope.outside) else {
                        continue;
                    };
                    let explicit = path_attribute(&tokens[..at]);
                    if delimiter == '{' {
                        let directory = if let Some(path) = explicit {
                            let mut directory = scope.explicit.clone();
                            directory.extend(path.split('/'));
                            directory
                        } else {
                            let mut directory = scope.conventional.clone();
                            directory.push(name);
                            directory
                        };
                        scopes.push(Scope {
                            explicit: directory.clone(),
                            conventional: directory,
                            depth: depth + 1,
                            outside: explicit.is_some_and(|path| !relative_literal(path)),
                        });
                    } else if let Some(path) = explicit {
                        children.extend(
                            resolve(&scope.explicit, path).map(|path| Self { path, flat: false }),
                        );
                    } else {
                        children.extend(
                            resolve(&scope.conventional, &format!("{name}.rs"))
                                .map(|path| Self { path, flat: true }),
                        );
                        children.extend(
                            resolve(&scope.conventional, &format!("{name}/mod.rs"))
                                .map(|path| Self { path, flat: false }),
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

struct Scope<'a> {
    explicit: Vec<&'a str>,
    conventional: Vec<&'a str>,
    depth: usize,
    outside: bool,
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
    tokens.windows(3).any(|item| {
        matches!(
            item,
            [Token::Ident("mod"), Token::Ident(_), Token::Punct(';')]
        )
    })
}

fn path_attribute<'a>(before: &[Token<'a>]) -> Option<&'a str> {
    let mut before = before;
    if matches!(before.last(), Some(Token::Punct(')'))) {
        let start = matching_open(before, '(', ')')?;
        if let [previous @ .., Token::Ident("pub")] = &before[..start] {
            before = previous;
        }
    } else if before.last() == Some(&Token::Ident("pub")) {
        before = &before[..before.len() - 1];
    }

    loop {
        match before.last() {
            Some(Token::Doc { .. }) => before = &before[..before.len() - 1],
            Some(Token::Punct(']')) => {
                let start = matching_open(before, '[', ']')?;
                let (Token::Punct('#'), previous) = before[..start].split_last()? else {
                    return None;
                };
                if let [
                    Token::Ident("path"),
                    Token::Punct('='),
                    Token::Str(path),
                    Token::Punct(']'),
                ] = &before[start + 1..]
                {
                    return Some(path);
                }
                before = previous;
            }
            _ => return None,
        }
    }
}

fn matching_open(tokens: &[Token<'_>], open: char, close: char) -> Option<usize> {
    let mut depth = 0;
    for (at, token) in tokens.iter().enumerate().rev() {
        match token {
            Token::Punct(punct) if *punct == close => depth += 1,
            Token::Punct(punct) if *punct == open => {
                depth -= 1;
                if depth == 0 {
                    return Some(at);
                }
            }
            _ => {}
        }
    }
    None
}

pub(crate) fn directory_of(file: &RepoPath) -> Vec<&str> {
    let mut parts: Vec<&str> = file.as_str().split('/').collect();
    parts.pop();
    parts
}

pub(crate) fn relative_path(
    base: &[&str],
    literal: &str,
    allowed: impl Fn(&[&str]) -> bool,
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

pub(crate) fn resolve_tracked(view: &RepoView, base: &[&str], literal: &str) -> Option<RepoPath> {
    relative_path(base, literal, |parts| {
        (view.symlinks.is_empty() && view.gitlinks.is_empty())
            || RepoPath::new(parts.join("/")).is_ok_and(|prefix| {
                !view.symlinks.contains(&prefix) && !view.gitlinks.contains(&prefix)
            })
    })
    .filter(|path| view.tracked_paths.contains(path))
}
