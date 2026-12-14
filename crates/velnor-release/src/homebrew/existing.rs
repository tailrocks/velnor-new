// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{
    Channel, FormulaConfig, FormulaVersion, HomebrewError, HomebrewKind, HomebrewTarget,
    SourceRepo, TagForm, Version, compare_formula_versions,
};
use crate::PreviewVersion;

pub(super) const SENTINEL_VERSION: Version = Version {
    major: 0,
    minor: 0,
    patch: 0,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseIdentity {
    pub tag: String,
    pub version: FormulaVersion,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExistingIdentity {
    pub channel: Channel,
    pub identity: ReleaseIdentity,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Existing {
    Absent,
    Sentinel,
    Present(ExistingIdentity, String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Write,
    Unchanged,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Keyword {
    Url,
    Version,
    Disable,
}

pub(super) fn directive(line: &str) -> Option<(Keyword, &str)> {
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

pub(super) fn literal(text: &str) -> Option<(&str, &str)> {
    let body = text.trim_start().strip_prefix('"')?;
    let (content, rest) = body.split_once('"')?;
    (!content.contains(['\\', '\n']) && !content.contains("#{")).then_some((content, rest.trim()))
}

fn tag_option(rest: &str) -> Option<&str> {
    let option = rest.strip_prefix(',')?.trim_start().strip_prefix("tag:")?;
    let (value, tail) = literal(option)?;
    tail.is_empty().then_some(value)
}

pub(super) fn release_tag_for<'text>(
    content: &'text str,
    source: &SourceRepo,
) -> Option<(&'text str, &'text str)> {
    let prefix = format!("https://github.com/{source}/releases/download/");
    let (tag, asset) = content.strip_prefix(prefix.as_str())?.split_once('/')?;
    (!tag.is_empty() && !asset.is_empty() && !asset.contains('/')).then_some((tag, asset))
}

fn release_tag<'text>(content: &'text str, formula: &FormulaConfig) -> Option<&'text str> {
    release_tag_for(content, &formula.source).map(|(tag, _)| tag)
}

pub(super) fn no_version(kind: HomebrewKind, name: &str, source: &SourceRepo) -> HomebrewError {
    HomebrewError::NoConsistentVersion {
        kind,
        formula: name.to_owned(),
        source: source.to_string(),
    }
}

fn parse_for_form(text: &str, formula: &FormulaConfig, form: &TagForm) -> Option<ReleaseIdentity> {
    let mut found_tag: Option<&str> = None;
    let mut found_stable: Option<Version> = None;
    let mut found_preview: Option<PreviewVersion> = None;
    for (keyword, rest) in text.lines().filter_map(directive) {
        match keyword {
            Keyword::Version => {
                if !matches!(form, TagForm::Preview) || found_preview.is_some() {
                    return None;
                }
                let (value, tail) = literal(rest)?;
                if !tail.is_empty() {
                    return None;
                }
                found_preview = Some(PreviewVersion::parse(value).ok()?);
            }
            Keyword::Disable => {}
            Keyword::Url => {
                let (content, tail) = literal(rest)?;
                let tag = release_tag(content, formula)?;
                if found_tag.is_some_and(|known| known != tag) {
                    return None;
                }
                match form {
                    TagForm::Preview => {
                        if !tail.is_empty() || form.commit_of(tag).is_none() {
                            return None;
                        }
                    }
                    TagForm::V | TagForm::Bare | TagForm::Prefixed { .. } => {
                        let version = form.version_of(tag)?;
                        let hint_ok = match form {
                            TagForm::Prefixed { .. } => {
                                tag_option(tail).is_some_and(|hint| hint == version.to_string())
                            }
                            _ => tail.is_empty(),
                        };
                        if !hint_ok {
                            return None;
                        }
                        found_stable = Some(version);
                    }
                }
                found_tag = Some(tag);
            }
        }
    }
    let tag = found_tag?;
    match form {
        TagForm::Preview => {
            let commit = form.commit_of(tag)?;
            let preview = found_preview?;
            preview.is_of(commit).then(|| ReleaseIdentity {
                tag: tag.to_owned(),
                version: FormulaVersion::Preview(preview),
            })
        }
        TagForm::V | TagForm::Bare | TagForm::Prefixed { .. } => {
            found_stable.map(|version| ReleaseIdentity {
                tag: tag.to_owned(),
                version: FormulaVersion::Stable(version),
            })
        }
    }
}

fn prefixed_form_from_text(text: &str, formula: &FormulaConfig) -> Option<TagForm> {
    text.lines().filter_map(directive).find_map(|(kw, rest)| {
        if kw != Keyword::Url {
            return None;
        }
        let (content, _) = literal(rest)?;
        let tag = release_tag(content, formula)?;
        let (prefix, _) = tag.rsplit_once('v')?;
        let template = format!("{prefix}v{{{{ version }}}}");
        TagForm::parse(&template).filter(|form| matches!(form, TagForm::Prefixed { .. }))
    })
}

pub fn parse_release_urls(
    text: &str,
    formula: &FormulaConfig,
) -> Result<ReleaseIdentity, HomebrewError> {
    parse_for_form(text, formula, &formula.tag).ok_or_else(|| {
        no_version(
            HomebrewKind::Formula,
            formula.name.as_str(),
            &formula.source,
        )
    })
}

fn parse_existing_release_urls(
    text: &str,
    formula: &FormulaConfig,
) -> Result<ExistingIdentity, HomebrewError> {
    if let Some(identity) = parse_for_form(text, formula, &formula.tag) {
        return Ok(ExistingIdentity {
            channel: formula.channel,
            identity,
        });
    }
    match formula.channel {
        Channel::Stable => {
            if let Some(identity) = parse_for_form(text, formula, &TagForm::Preview) {
                return Ok(ExistingIdentity {
                    channel: Channel::Preview,
                    identity,
                });
            }
        }
        Channel::Preview => {
            let candidates = [
                Some(TagForm::V),
                Some(TagForm::Bare),
                prefixed_form_from_text(text, formula),
            ];
            for form in candidates.into_iter().flatten() {
                if let Some(identity) = parse_for_form(text, formula, &form) {
                    return Ok(ExistingIdentity {
                        channel: Channel::Stable,
                        identity,
                    });
                }
            }
        }
    }
    Err(no_version(
        HomebrewKind::Formula,
        formula.name.as_str(),
        &formula.source,
    ))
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
        let identity = parse_existing_release_urls(text, formula)?;
        Ok(Self::Present(identity, text.to_owned()))
    }
}

pub fn decide<T: HomebrewTarget + ?Sized>(
    existing: &Existing,
    rendered: &str,
    target: &T,
    version: &FormulaVersion,
) -> Result<Decision, HomebrewError> {
    let Existing::Present(existing_identity, text) = existing else {
        return Ok(Decision::Write);
    };
    let kind = target.target_kind();
    if existing_identity.channel != target.channel() {
        return Err(HomebrewError::ChannelChanged {
            kind,
            formula: target.name().to_string(),
        });
    }
    let ordering = compare_formula_versions(target, &existing_identity.identity.version, version)?;
    if text == rendered {
        return Ok(Decision::Unchanged);
    }
    match ordering {
        std::cmp::Ordering::Greater => Err(HomebrewError::Downgrade {
            kind,
            formula: target.name().to_string(),
            existing: Box::new(existing_identity.identity.version.clone()),
            requested: Box::new(version.clone()),
        }),
        std::cmp::Ordering::Equal => Err(HomebrewError::SameVersionChanged {
            kind,
            formula: target.name().to_string(),
            version: version.clone(),
        }),
        std::cmp::Ordering::Less => Ok(Decision::Write),
    }
}
