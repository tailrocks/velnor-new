// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt::Write;

use velnor_model::RepoPath;

use crate::error::CiError;

const KEY_ID_LENGTH: usize = 22;
const SECRET_LENGTH: usize = 43;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pattern {
    pub name: &'static str,
    pub prefix: &'static str,
}

pub const PATTERNS: [Pattern; 2] = [
    Pattern {
        name: "cak_ key",
        prefix: "cak_",
    },
    Pattern {
        name: "cat_ access token",
        prefix: "cat_",
    },
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hit {
    pub line: usize,
    pub pattern: &'static str,
}

fn base64url(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-'
}

fn matches_at(rest: &[u8], pattern: Pattern) -> bool {
    let Some(body) = rest.strip_prefix(pattern.prefix.as_bytes()) else {
        return false;
    };
    let Some((key_id, tail)) = body.split_at_checked(KEY_ID_LENGTH) else {
        return false;
    };
    let Some((b'_', secret)) = tail.split_first() else {
        return false;
    };
    secret.len() >= SECRET_LENGTH
        && key_id.iter().copied().all(base64url)
        && secret[..SECRET_LENGTH].iter().copied().all(base64url)
}

#[must_use]
pub fn find(bytes: &[u8]) -> Vec<Hit> {
    let mut hits: Vec<Hit> = Vec::new();
    let mut line = 1;
    let mut line_start = 0;
    for (index, byte) in bytes.iter().enumerate() {
        match byte {
            b'\n' => {
                line += 1;
                line_start = hits.len();
            }
            b'c' => {
                for pattern in PATTERNS {
                    let hit = Hit {
                        line,
                        pattern: pattern.name,
                    };
                    if matches_at(&bytes[index..], pattern) && !hits[line_start..].contains(&hit) {
                        hits.push(hit);
                    }
                }
            }
            _ => {}
        }
    }
    hits
}

const WITHHELD: &str = "<path withheld: it holds a key pattern>";

#[must_use]
pub fn label(name: &[u8]) -> String {
    if !find(name).is_empty() {
        return WITHHELD.to_owned();
    }
    String::from_utf8_lossy(name)
        .chars()
        .map(|c| if c.is_control() { '?' } else { c })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Allowed(Vec<RepoPath>);

impl Allowed {
    pub fn parse(entries: &[String]) -> Result<Self, CiError> {
        entries
            .iter()
            .map(|entry| {
                let invalid =
                    || CiError::new(format!("--allow {entry:?} is not a repository path"));
                let text = entry.trim_end_matches('/');
                if text == "."
                    || text.contains(['*', '?', '[', ']', '\\'])
                    || text.split('/').any(|part| part.is_empty() || part == "..")
                {
                    return Err(invalid());
                }
                RepoPath::new(text).map_err(|_| invalid())
            })
            .collect::<Result<Vec<_>, _>>()
            .map(Self)
    }

    #[must_use]
    pub fn covers(&self, name: &[u8]) -> bool {
        std::str::from_utf8(name).is_ok_and(|text| {
            self.0.iter().any(|allowed| {
                text == allowed.as_str()
                    || text
                        .strip_prefix(allowed.as_str())
                        .is_some_and(|rest| rest.starts_with('/'))
            })
        })
    }
}

#[derive(Debug, Default)]
pub struct Scan {
    pub scanned: usize,
    pub allowed: usize,
    pub found: Vec<(String, Vec<Hit>)>,
}

impl Scan {
    pub fn skip(&mut self) {
        self.allowed += 1;
    }

    pub fn record(&mut self, name: &[u8], bytes: &[u8]) {
        self.scanned += 1;
        let mut hits: Vec<Hit> = find(name)
            .into_iter()
            .map(|hit| Hit { line: 0, ..hit })
            .collect();
        hits.extend(find(bytes));
        if !hits.is_empty() {
            self.found.push((label(name), hits));
        }
    }

    pub fn finish(self) -> Result<String, CiError> {
        if self.found.is_empty() {
            return Ok(format!(
                "scan-secrets: {} files scanned, {} allowed paths skipped, no key pattern found\n",
                self.scanned, self.allowed
            ));
        }
        let mut report = String::new();
        let mut count = 0;
        for (path, hits) in &self.found {
            for hit in hits {
                count += 1;
                let _ = if hit.line == 0 {
                    writeln!(report, "match {path}: {} in the file name", hit.pattern)
                } else {
                    writeln!(report, "match {path}:{}: {}", hit.line, hit.pattern)
                };
            }
        }
        let _ = write!(
            report,
            "scan-secrets: {count} key pattern matches in {} files; the matched text is not printed. Remove the value and rotate the credential, or, for a test fixture, list its path under allow",
            self.found.len()
        );
        Err(CiError::new(report))
    }
}
