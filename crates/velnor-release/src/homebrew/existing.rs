// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{FormulaConfig, HomebrewError, TagForm, Version};

const SENTINEL_VERSION: Version = Version {
    major: 0,
    minor: 0,
    patch: 0,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseIdentity {
    pub tag: String,
    pub version: Version,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Existing {
    Absent,
    Sentinel,
    Present(ReleaseIdentity, String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Write,
    Unchanged,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Keyword {
    Url,
    Version,
    Disable,
}

fn directive(line: &str) -> Option<(Keyword, &str)> {
    let line = line.trim_start();
    [
        ("url", Keyword::Url),
        ("version", Keyword::Version),
        ("disable!", Keyword::Disable),
    ]
    .into_iter()
    .find_map(|(word, keyword)| {
        let rest = line.strip_prefix(word)?;
        let boundary = rest
            .chars()
            .next()
            .is_none_or(|next| next.is_whitespace() || matches!(next, '"' | '('));
        boundary.then_some((keyword, rest))
    })
}

fn literal(text: &str) -> Option<(&str, &str)> {
    let body = text.trim_start().strip_prefix('"')?;
    let (content, rest) = body.split_once('"')?;
    (!content.contains(['\\', '\n']) && !content.contains("#{")).then_some((content, rest.trim()))
}

fn tag_option(rest: &str) -> Option<&str> {
    let option = rest.strip_prefix(',')?.trim_start().strip_prefix("tag:")?;
    let (value, tail) = literal(option)?;
    tail.is_empty().then_some(value)
}

fn release_tag<'text>(content: &'text str, formula: &FormulaConfig) -> Option<&'text str> {
    let prefix = format!("https://github.com/{}/releases/download/", formula.source);
    let (tag, asset) = content.strip_prefix(prefix.as_str())?.split_once('/')?;
    (!tag.is_empty() && !asset.is_empty() && !asset.contains('/')).then_some(tag)
}

fn no_version(formula: &FormulaConfig) -> HomebrewError {
    HomebrewError::NoConsistentVersion {
        formula: formula.name.to_string(),
        source: formula.source.to_string(),
    }
}

pub fn parse_release_urls(
    text: &str,
    formula: &FormulaConfig,
) -> Result<ReleaseIdentity, HomebrewError> {
    let mut found: Option<ReleaseIdentity> = None;
    for line in text.lines() {
        let Some((keyword, rest)) = directive(line) else {
            continue;
        };
        match keyword {
            Keyword::Version => return Err(no_version(formula)),
            Keyword::Disable => {}
            Keyword::Url => {
                let (content, tail) = literal(rest).ok_or_else(|| no_version(formula))?;
                let tag = release_tag(content, formula).ok_or_else(|| no_version(formula))?;
                let version = formula
                    .tag
                    .version_of(tag)
                    .ok_or_else(|| no_version(formula))?;
                let hint_ok = match &formula.tag {
                    TagForm::Prefixed { .. } => {
                        tag_option(tail).is_some_and(|hint| hint == version.to_string())
                    }
                    TagForm::V | TagForm::Bare | TagForm::Preview => tail.is_empty(),
                };
                if !hint_ok || found.as_ref().is_some_and(|known| known.tag != tag) {
                    return Err(no_version(formula));
                }
                found = Some(ReleaseIdentity {
                    tag: tag.to_owned(),
                    version,
                });
            }
        }
    }
    found.ok_or_else(|| no_version(formula))
}

fn is_sentinel(text: &str, formula: &FormulaConfig) -> bool {
    let mut disabled = false;
    let mut explicit = false;
    let mut release_urls = false;
    for (keyword, rest) in text.lines().filter_map(directive) {
        match keyword {
            Keyword::Disable => disabled = true,
            Keyword::Version => match literal(rest) {
                Some((value, "")) if Version::parse(value) == Some(SENTINEL_VERSION) => {
                    explicit = true;
                }
                _ => return false,
            },
            Keyword::Url => {
                let Some((content, _)) = literal(rest) else {
                    return false;
                };
                if let Some(tag) = release_tag(content, formula) {
                    if formula.tag.version_of(tag) != Some(SENTINEL_VERSION) {
                        return false;
                    }
                    release_urls = true;
                }
            }
        }
    }
    disabled && (explicit || release_urls)
}

impl Existing {
    pub fn classify(text: &str, formula: &FormulaConfig) -> Result<Self, HomebrewError> {
        if is_sentinel(text, formula) {
            return Ok(Self::Sentinel);
        }
        let identity = parse_release_urls(text, formula)?;
        Ok(Self::Present(identity, text.to_owned()))
    }
}

pub fn decide(
    existing: &Existing,
    rendered: &str,
    formula: &FormulaConfig,
    version: &Version,
) -> Result<Decision, HomebrewError> {
    let Existing::Present(identity, text) = existing else {
        return Ok(Decision::Write);
    };
    if text == rendered {
        return Ok(Decision::Unchanged);
    }
    match identity.version.cmp(version) {
        std::cmp::Ordering::Greater => Err(HomebrewError::Downgrade {
            formula: formula.name.to_string(),
            existing: identity.version,
            requested: *version,
        }),
        std::cmp::Ordering::Equal => Err(HomebrewError::SameVersionChanged {
            formula: formula.name.to_string(),
            version: *version,
        }),
        std::cmp::Ordering::Less => Ok(Decision::Write),
    }
}
