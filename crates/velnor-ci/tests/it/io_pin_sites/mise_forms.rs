// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::forms::{Site, TOOLS, Tool, UNREADABLE, boundary, site, token};

const VERSION: &str = "VELNOR_MISE version";
const SPECIFIERS: &str = "VELNOR_MISE specifiers";

struct Pattern {
    tool: Tool,
    text: String,
    offset: usize,
    bare: bool,
}

fn patterns() -> Vec<Pattern> {
    let mut out = Vec::new();
    for tool in TOOLS {
        for key in tool.keys() {
            for quote in ['"', '\''] {
                out.push(Pattern {
                    tool,
                    text: format!("{quote}{key}{quote} = "),
                    offset: 1,
                    bare: false,
                });
            }
            if !key.contains(':') {
                out.push(Pattern {
                    tool,
                    text: format!("{key} = "),
                    offset: 0,
                    bare: true,
                });
            }
        }
    }
    out
}

fn quoted_tokens(text: &str) -> Vec<&str> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        if byte == b']' {
            break;
        }
        if byte == b'"' || byte == b'\'' {
            let Some(length) = text[index + 1..].find(char::from(byte)) else {
                break;
            };
            out.push(token(&text[index + 1..index + 1 + length]));
            index += length + 2;
        } else {
            index += 1;
        }
    }
    out
}

fn or_unreadable(values: Vec<&str>) -> Vec<&str> {
    if values.is_empty() {
        vec![UNREADABLE]
    } else {
        values
    }
}

fn quoted_version(text: &str) -> &str {
    text.strip_prefix(['"', '\'']).map_or(UNREADABLE, token)
}

fn segment_values(segment: &str) -> Vec<(&'static str, &str)> {
    let mut found = Vec::new();
    if segment.contains("version = ") || segment.contains("specifiers = ") {
        if let Some((_, after)) = segment.split_once("version = ") {
            found.push((VERSION, quoted_version(after)));
        }
        if let Some((_, after)) = segment.split_once("specifiers = [") {
            for value in or_unreadable(quoted_tokens(after)) {
                found.push((SPECIFIERS, value));
            }
        }
        return found;
    }
    let trimmed = segment.trim_start();
    match trimmed.strip_prefix('[') {
        Some(rest) => {
            for value in or_unreadable(quoted_tokens(rest)) {
                found.push((VERSION, value));
            }
        }
        None => found.push((VERSION, quoted_version(trimmed))),
    }
    found
}

pub(super) fn mise_env(line_no: usize, line: &str, out: &mut Vec<Site>) {
    if !line.contains("VELNOR_MISE_") {
        return;
    }
    let patterns = patterns();
    for pattern in &patterns {
        for (start, _) in line.match_indices(pattern.text.as_str()) {
            if pattern.bare
                && !boundary(
                    line[..start].chars().next_back(),
                    &['_', '-', '.', '"', '\'', ':'],
                )
            {
                continue;
            }
            let mut segment = &line[start + pattern.text.len()..];
            for other in &patterns {
                segment = segment.split(other.text.as_str()).next().unwrap_or(segment);
            }
            let at = start + pattern.offset;
            for (form, value) in segment_values(segment) {
                out.push(site(pattern.tool, form, line_no, value).at(at));
            }
        }
    }
}
