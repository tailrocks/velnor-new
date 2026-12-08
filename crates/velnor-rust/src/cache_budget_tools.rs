// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{anchor_run, hex, host, valid_mise_version};

pub(super) fn scope_group(platform: &str, version: &str) -> Option<String> {
    if let Some((_, scope)) = version.split_once("-scope") {
        return (valid_mise_version(version.split_once("-scope")?.0)
            && scope.len() == 16
            && scope.bytes().all(|byte| {
                byte.is_ascii_digit() || byte.is_ascii_lowercase() && byte.is_ascii_hexdigit()
            }))
        .then(|| format!("{platform}-scope{scope}"));
    }
    (!version.is_empty()).then(|| platform.to_owned())
}

pub(super) fn anchor_platform(rest: &str) -> Option<String> {
    let (platform, rest) = rest.split_once("-mise")?;
    let scoped_version = rest.split_once("-scope").map(|(version, _)| version);
    let (version, suffix) = rest.split_once('-')?;
    let (scope, lock_and_run) = if let Some(scope) = suffix.strip_prefix("scope") {
        (Some(scope.get(..16)?), lock_and_run_scope(scope)?)
    } else {
        (None, suffix)
    };
    let (lock, run) = lock_and_run.split_at_checked(64)?;
    let group = match scope {
        Some(scope)
            if scoped_version.is_some_and(valid_mise_version)
                && scope.bytes().all(|byte| {
                    byte.is_ascii_digit() || byte.is_ascii_lowercase() && byte.is_ascii_hexdigit()
                }) =>
        {
            format!("{platform}-scope{scope}")
        }
        Some(_) => return None,
        None if !version.is_empty() => platform.to_owned(),
        None => return None,
    };
    (host(platform)
        && hex(lock, 64)
        && !lock.bytes().any(|byte| byte.is_ascii_uppercase())
        && anchor_run(run))
    .then_some(group)
}

fn lock_and_run_scope(scope: &str) -> Option<&str> {
    let (scope, rest) = scope.split_at_checked(16)?;
    scope
        .bytes()
        .all(|byte| byte.is_ascii_digit() || byte.is_ascii_lowercase() && byte.is_ascii_hexdigit())
        .then_some(rest.strip_prefix('-')?)
}
