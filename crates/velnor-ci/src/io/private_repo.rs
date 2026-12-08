// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::Duration;

use super::{OUTPUT_VARIABLE, append_to};
use crate::error::CiError;
use crate::private_repo::Rejection;
use crate::public_probe::Deadline;

const API_VARIABLE: &str = "VELNOR_API_URL";
const REPOSITORY_VARIABLE: &str = "GITHUB_REPOSITORY";
const TOKEN_VARIABLE: &str = "GITHUB_TOKEN";
const VERDICT_VARIABLE: &str = "VELNOR_REPOSITORY_PRIVATE";
const LOOKUP_TIMEOUT: Duration = Duration::from_secs(30);

fn variable(name: &str) -> Result<String, CiError> {
    std::env::var(name)
        .ok()
        .filter(|value| !value.is_empty())
        .ok_or_else(|| CiError::new(format!("{name} is not set")))
}

pub(super) fn require() -> Result<(), Rejection> {
    let repository = variable(REPOSITORY_VARIABLE).map_err(Rejection::Unavailable)?;
    let token = variable(TOKEN_VARIABLE).map_err(Rejection::Unavailable)?;
    let github = super::fetch::api_client(token, LOOKUP_TIMEOUT).map_err(Rejection::Unavailable)?;
    crate::private_repo::require_private(&repository, &github)
}

pub(super) fn confirmed() -> Result<(), CiError> {
    match std::env::var(VERDICT_VARIABLE).as_deref() {
        Ok("true") => Ok(()),
        _ => Err(CiError::new(
            "the repository was not confirmed private before the build",
        )),
    }
}

pub(super) fn run() -> Result<String, CiError> {
    let (private, unavailable) = match require() {
        Ok(()) => (true, false),
        Err(error) => {
            eprintln!(
                "{}",
                crate::escape::stderr_line(&format!(
                    "the base caches of private dependencies are not used: {error}"
                ))
            );
            (false, matches!(error, Rejection::Unavailable(_)))
        }
    };
    let line = if unavailable {
        "private=false\nunavailable=true\n".to_owned()
    } else {
        format!("private={private}\n")
    };
    append_to(OUTPUT_VARIABLE, &line)?;
    Ok(line)
}

fn not_anonymously_visible() -> Result<bool, CiError> {
    let repository = variable(REPOSITORY_VARIABLE)?;
    let (owner, name) = repository
        .split_once('/')
        .filter(|(owner, name)| !owner.is_empty() && !name.is_empty() && !name.contains('/'))
        .ok_or_else(|| CiError::new(format!("{REPOSITORY_VARIABLE} is not owner/name")))?;
    let api = variable(API_VARIABLE)?;
    if !super::http::trusted_api(&api) {
        return Err(CiError::new(format!(
            "set {API_VARIABLE} to github.api_url"
        )));
    }
    let target = velnor_model::GitRepository {
        owner: owner.to_owned(),
        name: name.to_owned(),
    };
    match super::public_repo::check_anonymous(&api, &target, Deadline::after(LOOKUP_TIMEOUT)) {
        Err(super::public_repo::Rejection::Private(_)) => Ok(true),
        Ok(_) => Ok(false),
        Err(super::public_repo::Rejection::Unproven(reason)) => Err(CiError::new(reason)),
    }
}

pub(super) fn recheck(args: &crate::cli_cache::PrivateRecheckArgs) -> Result<String, CiError> {
    let (line, unavailable) = match not_anonymously_visible() {
        Ok(true) => ("not_public=true\n".to_owned(), false),
        Ok(false) => {
            eprintln!("the repository is readable anonymously, so its private cache is not saved");
            ("not_public=false\n".to_owned(), false)
        }
        Err(error) => {
            eprintln!(
                "{}",
                crate::escape::stderr_line(&format!(
                    "the private cache is not saved because repository visibility is unavailable: {error}"
                ))
            );
            ("not_public=false\nunavailable=true\n".to_owned(), true)
        }
    };
    append_to(OUTPUT_VARIABLE, &line)?;
    if unavailable && args.fail_unavailable {
        return Err(CiError::new(
            "private asset producer cache save blocked: repository visibility lookup was unavailable",
        ));
    }
    Ok(line)
}
