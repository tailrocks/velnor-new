// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::existing::{Keyword, SENTINEL_VERSION, directive, literal, no_version, release_tag_for};
use super::{
    CaskConfig, Channel, Existing, ExistingIdentity, FormulaVersion, HomebrewError, HomebrewKind,
    PREVIEW_TAG_PREFIX, ReleaseIdentity, TagForm, Version,
};
use crate::PreviewVersion;

fn cask_url_literal(text: &str) -> Option<(&str, &str)> {
    let body = text.trim_start().strip_prefix('"')?;
    let (content, rest) = body.split_once('"')?;
    (!content.contains(['\\', '\n'])).then_some((content, rest.trim()))
}

fn resolve_tag_part(
    tag_part: &str,
    asset_part: &str,
    form: &TagForm,
    version_str: &str,
) -> Option<(String, FormulaVersion)> {
    let asset_ok = asset_part == "#{arch}" || !asset_part.contains("#{");
    if !asset_ok {
        return None;
    }
    match form {
        TagForm::Preview => {
            let preview = PreviewVersion::parse(version_str).ok()?;
            let tail = tag_part.strip_prefix(PREVIEW_TAG_PREFIX)?;
            if let Some(rest33) = tail.strip_prefix("#{version[-7..]}") {
                let valid_rest = rest33.len() == 33
                    && rest33
                        .bytes()
                        .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'));
                return valid_rest.then(|| {
                    (
                        format!("{PREVIEW_TAG_PREFIX}{}{rest33}", preview.short_commit()),
                        FormulaVersion::Preview(preview),
                    )
                });
            }
            let commit = form.commit_of(tag_part)?;
            preview
                .is_of(commit)
                .then(|| (tag_part.to_owned(), FormulaVersion::Preview(preview)))
        }
        TagForm::V | TagForm::Bare | TagForm::Prefixed { .. } => {
            let version = Version::parse(version_str)?;
            let interpolated = match form {
                TagForm::V => "v#{version}".to_owned(),
                TagForm::Bare => "#{version}".to_owned(),
                TagForm::Prefixed { prefix } => format!("{prefix}v#{{version}}"),
                TagForm::Preview => return None,
            };
            let literal_tag = match form {
                TagForm::V => format!("v{version}"),
                TagForm::Bare => version.to_string(),
                TagForm::Prefixed { prefix } => format!("{prefix}v{version}"),
                TagForm::Preview => return None,
            };
            (tag_part == interpolated || tag_part == literal_tag)
                .then_some((literal_tag, FormulaVersion::Stable(version)))
        }
    }
}

fn caveats_heredoc_marker(line: &str) -> Option<&str> {
    let rest = line.trim_start().strip_prefix("caveats")?;
    if !rest
        .chars()
        .next()
        .is_some_and(|ch| ch.is_ascii_whitespace())
    {
        return None;
    }
    let rhs = rest.trim();
    let raw = rhs
        .strip_prefix("<<~")
        .or_else(|| rhs.strip_prefix("<<-"))
        .or_else(|| rhs.strip_prefix("<<"))?;
    let marker = raw
        .strip_prefix('\'')
        .and_then(|inner| inner.strip_suffix('\''))
        .or_else(|| {
            raw.strip_prefix('"')
                .and_then(|inner| inner.strip_suffix('"'))
        })
        .unwrap_or(raw);
    (!marker.is_empty()
        && marker
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_'))
    .then_some(marker)
}

fn cask_directives(text: &str) -> Option<Vec<(Keyword, &str)>> {
    let mut directives = Vec::new();
    let mut heredoc: Option<&str> = None;
    for line in text.lines() {
        if let Some(marker) = heredoc {
            if line.trim() == marker {
                heredoc = None;
            }
            continue;
        }
        if let Some(marker) = caveats_heredoc_marker(line) {
            heredoc = Some(marker);
            continue;
        }
        if let Some(found) = directive(line) {
            directives.push(found);
        }
    }
    heredoc.is_none().then_some(directives)
}

fn parse_cask_for_form(text: &str, cask: &CaskConfig, form: &TagForm) -> Option<ReleaseIdentity> {
    let mut found_version: Option<&str> = None;
    let mut urls = Vec::new();
    for (keyword, rest) in cask_directives(text)? {
        match keyword {
            Keyword::Version => {
                if found_version.is_some() {
                    return None;
                }
                let (value, tail) = literal(rest)?;
                if !tail.is_empty() {
                    return None;
                }
                found_version = Some(value);
            }
            Keyword::Disable => {}
            Keyword::Url => {
                let (content, tail) = cask_url_literal(rest)?;
                if !tail.is_empty() {
                    return None;
                }
                let (tag_part, asset_part) = release_tag_for(content, &cask.source)?;
                urls.push((tag_part, asset_part));
            }
        }
    }
    let version_str = found_version?;
    if urls.is_empty() {
        return None;
    }
    let mut resolved: Option<(String, FormulaVersion)> = None;
    for (tag_part, asset_part) in urls {
        let current = resolve_tag_part(tag_part, asset_part, form, version_str)?;
        if let Some((known_tag, _)) = &resolved
            && *known_tag != current.0
        {
            return None;
        }
        resolved = Some(current);
    }
    let (tag, version) = resolved?;
    Some(ReleaseIdentity { tag, version })
}

fn prefixed_cask_form_from_text(text: &str, cask: &CaskConfig) -> Option<TagForm> {
    cask_directives(text)?.into_iter().find_map(|(kw, rest)| {
        if kw != Keyword::Url {
            return None;
        }
        let (content, _) = cask_url_literal(rest)?;
        let (tag_part, _) = release_tag_for(content, &cask.source)?;
        let prefix = tag_part
            .strip_suffix("v#{version}")
            .or_else(|| tag_part.rsplit_once('v').map(|(prefix, _)| prefix))?;
        let template = format!("{prefix}v{{{{ version }}}}");
        TagForm::parse(&template).filter(|form| matches!(form, TagForm::Prefixed { .. }))
    })
}

pub fn parse_cask_release_urls(
    text: &str,
    cask: &CaskConfig,
) -> Result<ReleaseIdentity, HomebrewError> {
    parse_cask_for_form(text, cask, &cask.tag)
        .ok_or_else(|| no_version(HomebrewKind::Cask, cask.name.as_str(), &cask.source))
}

fn parse_existing_cask_release_urls(
    text: &str,
    cask: &CaskConfig,
) -> Result<ExistingIdentity, HomebrewError> {
    if let Some(identity) = parse_cask_for_form(text, cask, &cask.tag) {
        return Ok(ExistingIdentity {
            channel: cask.channel,
            identity,
        });
    }
    match cask.channel {
        Channel::Stable => {
            if let Some(identity) = parse_cask_for_form(text, cask, &TagForm::Preview) {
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
                prefixed_cask_form_from_text(text, cask),
            ];
            for form in candidates.into_iter().flatten() {
                if let Some(identity) = parse_cask_for_form(text, cask, &form) {
                    return Ok(ExistingIdentity {
                        channel: Channel::Stable,
                        identity,
                    });
                }
            }
        }
    }
    Err(no_version(
        HomebrewKind::Cask,
        cask.name.as_str(),
        &cask.source,
    ))
}

fn is_cask_sentinel(text: &str, cask: &CaskConfig) -> bool {
    let Some(directives) = cask_directives(text) else {
        return false;
    };
    let mut disabled = false;
    let mut saw_sentinel_version = false;
    for (keyword, rest) in directives {
        match keyword {
            Keyword::Disable => disabled = true,
            Keyword::Version => match literal(rest) {
                Some((value, "")) if Version::parse(value) == Some(SENTINEL_VERSION) => {
                    if saw_sentinel_version {
                        return false;
                    }
                    saw_sentinel_version = true;
                }
                _ => return false,
            },
            Keyword::Url => {
                let Some((content, "")) = cask_url_literal(rest) else {
                    return false;
                };
                if let Some((tag_part, _)) = release_tag_for(content, &cask.source) {
                    let tag_ok = match &cask.tag {
                        TagForm::V => {
                            tag_part == "v#{version}"
                                || cask.tag.version_of(tag_part) == Some(SENTINEL_VERSION)
                        }
                        TagForm::Bare => {
                            tag_part == "#{version}"
                                || cask.tag.version_of(tag_part) == Some(SENTINEL_VERSION)
                        }
                        TagForm::Prefixed { prefix } => {
                            tag_part == format!("{prefix}v#{{version}}")
                                || cask.tag.version_of(tag_part) == Some(SENTINEL_VERSION)
                        }
                        TagForm::Preview => false,
                    };
                    if !tag_ok {
                        return false;
                    }
                }
            }
        }
    }
    disabled && saw_sentinel_version
}

impl Existing {
    pub fn classify_cask(text: &str, cask: &CaskConfig) -> Result<Self, HomebrewError> {
        if is_cask_sentinel(text, cask) {
            return Ok(Self::Sentinel);
        }
        let identity = parse_existing_cask_release_urls(text, cask)?;
        Ok(Self::Present(identity, text.to_owned()))
    }
}
