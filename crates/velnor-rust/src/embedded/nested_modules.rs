// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::doc_steps::tokens::Token;
use crate::select::relative;
use velnor_model::{RepoPath, RepoView};

use super::resolve;

pub(super) fn reads(
    view: &RepoView,
    tokens: &[Token<'_>],
    file: &RepoPath,
    nested: &[RepoPath],
    has_owned: bool,
) -> (Vec<RepoPath>, bool) {
    let directory = file.parent();
    let overlaps = nested.iter().any(|child| {
        directory.as_ref() == Some(child)
            || relative(directory.as_ref(), child).is_some()
            || directory
                .as_ref()
                .is_some_and(|directory| relative(Some(child), directory).is_some())
    }) || (has_owned
        && view
            .symlinks
            .iter()
            .chain(&view.gitlinks)
            .any(|link| relative(directory.as_ref(), link).is_some()));
    if !overlaps {
        return (Vec::new(), false);
    }
    let conventional = matches!(
        file.as_str().rsplit('/').next(),
        Some("lib.rs" | "main.rs" | "mod.rs")
    );
    let base: Vec<_> = directory
        .as_ref()
        .map_or_else(Vec::new, |dir| dir.as_str().split('/').collect());
    let mut reads = Vec::new();
    let mut unresolved = false;
    let mut depth = 0usize;
    for (at, token) in tokens.iter().enumerate() {
        match token {
            Token::Punct('{') => depth += 1,
            Token::Punct('}') => depth = depth.saturating_sub(1),
            Token::Ident("mod") => {
                let Some([Token::Ident(name), Token::Punct(end), ..]) = tokens.get(at + 1..) else {
                    continue;
                };
                if !matches!(*end, ';' | '{') {
                    continue;
                }
                if *end == '{' {
                    continue;
                }
                if direct_path(tokens, at) {
                    continue;
                }
                if depth > 0 || !conventional {
                    unresolved = true;
                    continue;
                }
                for candidate in [format!("{name}.rs"), format!("{name}/mod.rs")] {
                    let joined = base
                        .iter()
                        .copied()
                        .chain([candidate.as_str()])
                        .collect::<Vec<_>>()
                        .join("/");
                    let Ok(path) = RepoPath::new(joined) else {
                        unresolved = true;
                        continue;
                    };
                    if linked(view, &path) {
                        unresolved = true;
                        continue;
                    }
                    if !nested
                        .iter()
                        .any(|child| relative(Some(child), &path).is_some())
                        || !view.tracked_paths.contains(&path)
                    {
                        continue;
                    }
                    match resolve(view, &base, &candidate) {
                        Some(path) => reads.push(path),
                        None => unresolved = true,
                    }
                }
            }
            _ => {}
        }
    }
    (reads, unresolved)
}

fn direct_path(tokens: &[Token<'_>], at: usize) -> bool {
    let mut end = at;
    if end > 0 && matches!(tokens[end - 1], Token::Ident("pub")) {
        end -= 1;
    } else if end > 0 && matches!(tokens[end - 1], Token::Punct(')')) {
        let mut start = end - 1;
        let mut depth = 1usize;
        while start > 0 && depth > 0 {
            start -= 1;
            match tokens[start] {
                Token::Punct(')') => depth += 1,
                Token::Punct('(') => depth -= 1,
                _ => {}
            }
        }
        if depth == 0 && start > 0 && matches!(tokens[start - 1], Token::Ident("pub")) {
            end = start - 1;
        }
    }
    while end > 0 && matches!(tokens[end - 1], Token::Punct(']')) {
        let mut start = end - 1;
        let mut depth = 1usize;
        while start > 0 && depth > 0 {
            start -= 1;
            match tokens[start] {
                Token::Punct(']') => depth += 1,
                Token::Punct('[') => depth -= 1,
                _ => {}
            }
        }
        if depth != 0 || start == 0 || !matches!(tokens[start - 1], Token::Punct('#')) {
            break;
        }
        if matches!(
            &tokens[start + 1..end - 1],
            [Token::Ident("path"), Token::Punct('='), Token::Str(_)]
        ) {
            return true;
        }
        end = start - 1;
    }
    false
}

fn linked(view: &RepoView, path: &RepoPath) -> bool {
    let text = path.as_str();
    text.match_indices('/')
        .map(|(at, _)| &text[..at])
        .chain([text])
        .filter_map(|part| RepoPath::new(part).ok())
        .any(|part| view.symlinks.contains(&part) || view.gitlinks.contains(&part))
}
