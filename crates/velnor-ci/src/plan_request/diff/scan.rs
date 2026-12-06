// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::lex::{Token, tokenize};

const PARENT_WINDOW: usize = 12;

const INCLUDE_MACROS: &[&str] = &["include_str", "include_bytes", "include"];

const FS_CALLS: &[&str] = &[
    "read",
    "read_to_string",
    "read_dir",
    "open",
    "metadata",
    "symlink_metadata",
    "canonicalize",
    "copy",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum ReadTarget {
    Path(String),
    Outside,
    Walk(String),
    Unbounded(&'static str),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SourceRead {
    pub(super) file: String,
    pub(super) target: ReadTarget,
    pub(super) compiled: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct FileReads {
    pub(super) reads: Vec<SourceRead>,
    pub(super) literals: Vec<String>,
    pub(super) parent_chain: usize,
    pub(super) anchored: bool,
    pub(super) escapes: bool,
}

pub(super) fn scan_source(file: &str, package_dir: &str, text: &str) -> FileReads {
    let tokens = tokenize(text);
    let file_dir = file.rsplit_once('/').map_or("", |(dir, _)| dir);
    let mut scan = Scan {
        tokens: &tokens,
        file_dir,
        package_dir,
        targets: Vec::new(),
        anchored: false,
        escapes: false,
        literals: Vec::new(),
        parent_at: Vec::new(),
        ancestors: false,
    };
    scan.run();
    let parent_chain = scan.parent_chain();
    FileReads {
        reads: scan
            .targets
            .into_iter()
            .map(|(target, compiled)| SourceRead {
                file: file.to_owned(),
                target,
                compiled,
            })
            .collect(),
        anchored: scan.anchored,
        escapes: scan.escapes,
        parent_chain,
        literals: scan.literals,
    }
}

enum Concat {
    Read(ReadTarget),
    BuildOutput,
    Unanchored,
}

struct Scan<'a> {
    tokens: &'a [Token],
    file_dir: &'a str,
    package_dir: &'a str,
    targets: Vec<(ReadTarget, bool)>,
    anchored: bool,
    escapes: bool,
    literals: Vec<String>,
    parent_at: Vec<usize>,
    ancestors: bool,
}

impl Scan<'_> {
    fn run(&mut self) {
        let mut at = 0;
        let mut attribute_depth = 0usize;
        while let Some(token) = self.tokens.get(at) {
            match token {
                Token::Ident(word)
                    if self.is_macro(at) && INCLUDE_MACROS.contains(&word.as_str()) =>
                {
                    let (args, next) = group(self.tokens, at + 2);
                    if let Some(target) = self.include_target(args) {
                        self.targets.push((target, word == "include"));
                    }
                    at = next;
                    continue;
                }
                Token::Ident(word) if word == "concat" && self.is_macro(at) => {
                    let (args, next) = group(self.tokens, at + 2);
                    if let Concat::Read(target) = self.concat_target(args) {
                        self.anchored = true;
                        self.targets.push((target, false));
                        at = next;
                        continue;
                    }
                }
                Token::Ident(word) if FS_CALLS.contains(&word.as_str()) => self.fs_call(at),
                Token::Ident(word) if word == "path" && attribute_depth > 0 => {
                    self.path_attribute(at);
                }
                Token::Ident(word) if word == "current_dir" => self.anchored = true,
                Token::Ident(word) if word == "parent" || word == "ancestors" => {
                    self.escapes = true;
                    if self.is_call(at) {
                        self.parent_at.push(at);
                        self.ancestors |= word == "ancestors";
                    }
                }
                Token::Str(body) if self.is_compared(at) => {
                    self.escapes |= body.split('/').any(|component| component == "..");
                }
                Token::Str(body) => self.literal(body),
                Token::Punct('[') if attribute_depth > 0 || self.opens_attribute(at) => {
                    attribute_depth += 1;
                }
                Token::Punct(']') if attribute_depth > 0 => attribute_depth -= 1,
                _ => {}
            }
            at += 1;
        }
    }

    fn parent_chain(&self) -> usize {
        if self.ancestors {
            return usize::MAX;
        }
        let (mut best, mut run, mut last) = (0, 0, None::<usize>);
        for &at in &self.parent_at {
            run = if last.is_some_and(|before| at - before <= PARENT_WINDOW) {
                run + 1
            } else {
                1
            };
            best = best.max(run);
            last = Some(at);
        }
        best
    }

    fn is_call(&self, at: usize) -> bool {
        let before = |back: usize| {
            at.checked_sub(back)
                .and_then(|index| self.tokens.get(index))
        };
        self.tokens.get(at + 1) == Some(&Token::Punct('(')) || before(1) == Some(&Token::Punct(':'))
    }

    fn is_compared(&self, at: usize) -> bool {
        let before = |back: usize| {
            at.checked_sub(back)
                .and_then(|index| self.tokens.get(index))
        };
        let eq = Some(&Token::Punct('='));
        let next = self.tokens.get(at + 1);
        let after = self.tokens.get(at + 2);
        (next == eq && (after == eq || after == Some(&Token::Punct('>'))))
            || (before(1) == eq && (before(2) == eq || before(2) == Some(&Token::Punct('!'))))
    }

    fn is_macro(&self, at: usize) -> bool {
        self.tokens.get(at + 1) == Some(&Token::Punct('!'))
            && self.tokens.get(at + 2) == Some(&Token::Punct('('))
    }

    fn opens_attribute(&self, at: usize) -> bool {
        let before = |back: usize| {
            at.checked_sub(back)
                .and_then(|index| self.tokens.get(index))
        };
        before(1) == Some(&Token::Punct('#'))
            || (before(1) == Some(&Token::Punct('!')) && before(2) == Some(&Token::Punct('#')))
    }

    fn literal(&mut self, body: &str) {
        self.literals.push(body.to_owned());
        if body == "CARGO_MANIFEST_DIR" {
            self.anchored = true;
        } else if body.split('/').any(|component| component == "..") {
            self.escapes = true;
        }
    }

    fn include_target(&self, args: &[Token]) -> Option<ReadTarget> {
        match args {
            [Token::Str(body)] => Some(resolve_literal(self.file_dir, body)),
            [
                Token::Ident(word),
                Token::Punct('!'),
                Token::Punct('('),
                inner @ ..,
                Token::Punct(')'),
            ] if word == "concat" => match self.concat_target(inner) {
                Concat::Read(target) => Some(target),
                Concat::BuildOutput => None,
                Concat::Unanchored => Some(ReadTarget::Unbounded("include_argument")),
            },
            _ => Some(ReadTarget::Unbounded("include_argument")),
        }
    }

    fn concat_target(&self, args: &[Token]) -> Concat {
        let parts: Vec<&[Token]> = args.split(|token| *token == Token::Punct(',')).collect();
        let Some((first, rest)) = parts.split_first() else {
            return Concat::Unanchored;
        };
        let base = match env_name(first) {
            Some("CARGO_MANIFEST_DIR") => self.package_dir,
            Some("OUT_DIR") => return Concat::BuildOutput,
            _ => return Concat::Unanchored,
        };
        let mut tail = String::new();
        for part in rest {
            match part {
                [Token::Str(body)] => tail.push_str(body),
                [] => {}
                _ => return Concat::Read(ReadTarget::Unbounded("include_argument")),
            }
        }
        Concat::Read(resolve(base, &tail))
    }

    fn path_attribute(&mut self, at: usize) {
        if self.tokens.get(at + 1) == Some(&Token::Punct('='))
            && let Some(Token::Str(body)) = self.tokens.get(at + 2)
        {
            self.targets
                .push((resolve_literal(self.file_dir, body), true));
        }
    }

    fn fs_call(&mut self, at: usize) {
        if self.tokens.get(at + 1) != Some(&Token::Punct('(')) {
            return;
        }
        if let Some(Token::Str(body)) = self.tokens.get(at + 2)
            && body.split('/').next() == Some("..")
        {
            let target = match (self.tokens.get(at), resolve(self.package_dir, body)) {
                (Some(Token::Ident(word)), ReadTarget::Path(path)) if word == "read_dir" => {
                    ReadTarget::Walk(path)
                }
                (_, target) => target,
            };
            self.targets.push((target, false));
        }
    }
}

fn group(tokens: &[Token], open: usize) -> (&[Token], usize) {
    let mut depth = 0usize;
    for (index, token) in tokens.iter().enumerate().skip(open) {
        match token {
            Token::Punct('(' | '[' | '{') => depth += 1,
            Token::Punct(')' | ']' | '}') => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return (tokens.get(open + 1..index).unwrap_or_default(), index + 1);
                }
            }
            _ => {}
        }
    }
    (tokens.get(open + 1..).unwrap_or_default(), tokens.len())
}

fn env_name(part: &[Token]) -> Option<&str> {
    match part {
        [
            Token::Ident(word),
            Token::Punct('!'),
            Token::Punct('('),
            Token::Str(name),
            Token::Punct(')'),
        ] if word == "env" => Some(name),
        _ => None,
    }
}

fn resolve_literal(dir: &str, literal: &str) -> ReadTarget {
    if literal.starts_with('/') {
        ReadTarget::Outside
    } else {
        resolve(dir, literal)
    }
}

pub(super) fn resolve(dir: &str, relative: &str) -> ReadTarget {
    let mut parts: Vec<&str> = dir.split('/').filter(|part| !part.is_empty()).collect();
    for component in relative.split('/') {
        match component {
            "" | "." => {}
            ".." => {
                if parts.pop().is_none() {
                    return ReadTarget::Outside;
                }
            }
            other => parts.push(other),
        }
    }
    ReadTarget::Path(parts.join("/"))
}
