// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{ShellCommand, assignment};

const ENV_VALUE_OPTIONS: &str = "-u --unset -C --chdir --argv0 -P -a";
const ENV_FLAG_OPTIONS: &str = "--ignore-environment --null --debug --list-signal-handling --help --version --block-signal --default-signal --ignore-signal";
const ENV_ATTACHED_OPTIONS: &str =
    "--unset= --chdir= --argv0= --block-signal= --default-signal= --ignore-signal=";

fn env_value_option(word: &str) -> bool {
    ENV_VALUE_OPTIONS.split(' ').any(|option| option == word)
}

fn env_flag_option(word: &str) -> bool {
    if ENV_FLAG_OPTIONS.split(' ').any(|option| option == word)
        || ENV_ATTACHED_OPTIONS
            .split(' ')
            .any(|prefix| word.starts_with(prefix))
    {
        return true;
    }
    let Some(flags) = word.strip_prefix('-') else {
        return false;
    };
    if flags.is_empty() || flags.starts_with('-') {
        return false;
    }
    flags
        .chars()
        .all(|character| matches!(character, 'i' | '0' | 'v'))
        || flags.starts_with(['u', 'C', 'P', 'a'])
}

fn split_string_words(value: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut started = false;
    let mut characters = value.chars();
    while let Some(character) = characters.next() {
        match character {
            ' ' | '\t' | '\n' | '\r' => {
                if started {
                    words.push(std::mem::take(&mut current));
                    started = false;
                }
            }
            '\\' => {
                if let Some(next) = characters.next() {
                    if next != '\n' {
                        current.push(next);
                        started = true;
                    }
                } else {
                    current.push('\\');
                    started = true;
                }
            }
            '\'' => {
                started = true;
                for inner in characters.by_ref() {
                    if inner == '\'' {
                        break;
                    }
                    current.push(inner);
                }
            }
            '"' => {
                started = true;
                while let Some(inner) = characters.next() {
                    match inner {
                        '"' => break,
                        '\\' => {
                            if let Some(next) = characters.next()
                                && next != '\n'
                            {
                                current.push(next);
                            }
                        }
                        other => current.push(other),
                    }
                }
            }
            other => {
                current.push(other);
                started = true;
            }
        }
    }
    if started {
        words.push(current);
    }
    words
}

fn split_string_option(word: &str) -> Option<(usize, Option<String>)> {
    if word == "--split-string" {
        return Some((2, None));
    }
    if let Some(value) = word.strip_prefix("--split-string=") {
        return Some((1, Some(value.to_owned())));
    }
    let flags = word.strip_prefix('-')?;
    if flags.starts_with('-') {
        return None;
    }
    let index = flags.find('S')?;
    if !flags[..index]
        .chars()
        .all(|character| matches!(character, 'i' | '0' | 'v'))
    {
        return None;
    }
    let tail = &flags[index + 1..];
    if tail.is_empty() {
        Some((2, None))
    } else {
        Some((1, Some(tail.to_owned())))
    }
}

fn expand_split_string(words: &mut Vec<String>, index: usize) {
    let Some(word) = words.get(index).cloned() else {
        return;
    };
    let Some((consumed, attached)) = split_string_option(&word) else {
        return;
    };
    let end = (index + consumed).min(words.len());
    let value = attached.or_else(|| words.get(index + 1).cloned());
    let Some(value) = value else {
        words.drain(index..end);
        return;
    };
    words.splice(index..end, split_string_words(&value));
}

pub(super) fn parse_segment(tokens: &[(String, usize, usize)]) -> ShellCommand {
    let mut words: Vec<String> = tokens.iter().map(|(word, _, _)| word.clone()).collect();
    let mut env = Vec::new();
    let mut index = 0;
    while let Some(word) = words.get(index)
        && let Some((name, value)) = assignment(word)
    {
        env.push((name.to_owned(), value.to_owned()));
        index += 1;
    }
    if words.get(index).map(String::as_str) == Some("export") {
        index += 1;
        while let Some(word) = words.get(index)
            && let Some((name, value)) = assignment(word)
        {
            env.push((name.to_owned(), value.to_owned()));
            index += 1;
        }
        return ShellCommand {
            env,
            argv: words.get(index..).unwrap_or_default().to_vec(),
            exported: true,
        };
    }
    if words.get(index).map(String::as_str) == Some("env") {
        let env_start = index;
        index += 1;
        let mut unknown = false;
        while index < words.len() {
            let word = words[index].clone();
            if word == "--" {
                index += 1;
                break;
            }
            if env_value_option(&word) {
                index += 2;
                continue;
            }
            if split_string_option(&word).is_some() {
                expand_split_string(&mut words, index);
                continue;
            }
            if word.starts_with('-') {
                if env_flag_option(&word) {
                    index += 1;
                    continue;
                }
                unknown = true;
                break;
            }
            if let Some((name, value)) = assignment(&word) {
                env.push((name.to_owned(), value.to_owned()));
                index += 1;
                continue;
            }
            break;
        }
        if unknown {
            index = env_start;
        }
    }
    ShellCommand {
        env,
        argv: words.get(index..).unwrap_or_default().to_vec(),
        exported: false,
    }
}
