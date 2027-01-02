// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

fn glob_match(pattern: &[u8], text: &[u8]) -> bool {
    let mut at = (0_usize, 0_usize);
    let mut star: Option<(usize, usize)> = None;
    while at.1 < text.len() {
        if at.0 < pattern.len() && pattern[at.0] == b'*' {
            if pattern.get(at.0 + 1) == Some(&b'*') {
                let next = at.0 + 2;
                if next == pattern.len() {
                    return true;
                }
                star = Some((next, at.1));
                at.0 = next;
                continue;
            }
            star = Some((at.0 + 1, at.1));
            at.0 += 1;
            continue;
        }
        let matched = at.0 < pattern.len()
            && (pattern[at.0] == b'?' && text[at.1] != b'/' || pattern[at.0] == text[at.1]);
        if matched {
            at.0 += 1;
            at.1 += 1;
            continue;
        }
        let Some((resume, consumed)) = star else {
            return false;
        };
        if text[consumed] == b'/' {
            return false;
        }
        star = Some((resume, consumed + 1));
        at = (resume, consumed + 1);
    }
    while at.0 < pattern.len() && pattern[at.0] == b'*' {
        at.0 += 1;
    }
    at.0 == pattern.len()
}

fn unanchored_match(pattern: &[u8], path: &[u8]) -> bool {
    path.split(|byte| *byte == b'/')
        .any(|part| glob_match(pattern, part))
}

fn one_pattern(pattern: &str, path: &[u8]) -> Option<bool> {
    let mut text = pattern.trim();
    let negated = text.starts_with('!');
    if negated {
        text = &text[1..];
    }
    if text.is_empty() {
        return None;
    }
    let anchored = text.starts_with('/');
    text = text.trim_start_matches('/');
    let directory = text.ends_with('/');
    let pattern = text.trim_end_matches('/');
    if pattern.is_empty() {
        return None;
    }
    let bytes = pattern.as_bytes();
    let selected = if directory {
        let mut selected = false;
        for (at, byte) in path.iter().enumerate() {
            if *byte == b'/' && glob_match(bytes, &path[..at]) {
                selected = true;
                break;
            }
        }
        selected
    } else if anchored || pattern.contains('/') {
        glob_match(bytes, path)
    } else {
        unanchored_match(bytes, path)
    };
    Some(if negated { !selected } else { selected })
}

fn no_cone(patterns: &[String], path: &[u8]) -> bool {
    let mut selected = false;
    let mut decided = false;
    for pattern in patterns.iter().rev() {
        if let Some(value) = one_pattern(pattern, path) {
            selected = value;
            decided = true;
            break;
        }
    }
    decided && selected
}

fn cone(patterns: &[String], path: &[u8]) -> bool {
    if !path.contains(&b'/') {
        return true;
    }
    for pattern in patterns {
        let text = pattern.trim().trim_start_matches('/').trim_end_matches('/');
        if text.is_empty() {
            continue;
        }
        let base = text.as_bytes();
        if path == base || path.starts_with(&[base, b"/"].concat()) {
            return true;
        }
        let mut at = 0;
        while let Some(offset) = path[at..].iter().position(|byte| *byte == b'/') {
            let boundary = at + offset;
            if path[..boundary] == *base {
                return true;
            }
            at = boundary + 1;
        }
    }
    false
}

pub(super) fn selected(patterns: &[String], cone_mode: bool, path: &[u8]) -> bool {
    if patterns.is_empty() {
        return true;
    }
    if cone_mode {
        cone(patterns, path)
    } else {
        no_cone(patterns, path)
    }
}
