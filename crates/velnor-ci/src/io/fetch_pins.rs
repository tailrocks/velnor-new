// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Deserialize;

use crate::cli::FetchArgs;
use crate::error::CiError;
use crate::github::{GitHub, Repo};

use super::fetch::{Access, api_url};
use super::fetch_pin_files::Checkout;
use super::fetch_server::Server;
use super::http::{DEFAULT_TIMEOUT, HttpGitHub, StrictGitHub};
use super::inputs_batch::listed_manifests;

const OWNER_VARIABLE: &str = "GITHUB_REPOSITORY_OWNER";
const EXCEPTIONS_FILE: &str = ".velnor/pin-exceptions.toml";
const LOCK_LIMIT: u64 = 16 * 1024 * 1024;
const EXCEPTIONS_LIMIT: u64 = 64 * 1024;
const COMMIT_DIGITS: usize = 40;
const MONTHS: [u64; 12] = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
const TAGS_PER_PAGE: usize = 100;
const SECONDS_PER_DAY: u64 = 86_400;

#[derive(Deserialize)]
struct Lock {
    #[serde(default)]
    package: Vec<Package>,
    #[serde(default)]
    patch: Patch,
}

#[derive(Default, Deserialize)]
struct Patch {
    #[serde(default)]
    unused: Vec<Package>,
}

#[derive(Deserialize)]
struct Package {
    source: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Exceptions {
    #[serde(default)]
    exception: Vec<Exception>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Exception {
    repository: String,
    commit: String,
    expires: String,
    reason: String,
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Source {
    path: String,
    commit: String,
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Pin {
    repository: String,
    commit: String,
}

#[derive(Deserialize)]
struct Comparison {
    status: String,
}

#[derive(Deserialize)]
struct Tag {
    commit: TagCommit,
}

#[derive(Deserialize)]
struct TagCommit {
    sha: String,
}

pub(super) fn check_listed(args: &FetchArgs, access: Access<'_>) -> Result<(), CiError> {
    let Some(token) = access.token() else {
        return Ok(());
    };
    let github = StrictGitHub(HttpGitHub::strict(
        api_url()?,
        token.to_owned(),
        DEFAULT_TIMEOUT,
    ));
    let server = Server::from_environment()?;
    check(&github, server.host(), &listed_manifests(args)?)
}

fn check(github: &dyn GitHub, host: &str, manifests: &[PathBuf]) -> Result<(), CiError> {
    let checkout = Checkout::current()?;
    let exceptions = exceptions(&checkout)?;
    let sources = sources(&checkout, host, manifests)?;
    if sources.is_empty() && exceptions.is_empty() {
        return Ok(());
    }
    let owner = std::env::var(OWNER_VARIABLE)
        .ok()
        .filter(|owner| !owner.is_empty())
        .ok_or_else(|| {
            CiError::new(format!(
                "set {OWNER_VARIABLE}: the git pins of its repositories must be checked"
            ))
        })?;
    let pins = pins(&sources, &owner)?;
    let today = today()?;
    let mut used = BTreeSet::new();
    let mut failures = Vec::new();
    for pin in &pins {
        if kept(github, pin)? {
            continue;
        }
        let repository = &pin.repository;
        let exception = exceptions.iter().enumerate().find(|(_, exception)| {
            exception.repository.eq_ignore_ascii_case(repository)
                && exception.commit.eq_ignore_ascii_case(&pin.commit)
        });
        match exception {
            Some((index, exception)) => {
                used.insert(index);
                if expired(&today, &exception.expires) {
                    failures.push(format!(
                        "{repository} {}: the exception expired on {}",
                        pin.commit, exception.expires
                    ));
                }
            }
            None => failures.push(format!(
                "{repository} {}: on neither the default branch nor a tag",
                pin.commit
            )),
        }
    }
    failures.extend(
        exceptions
            .iter()
            .enumerate()
            .filter(|(index, _)| !used.contains(index))
            .map(|(_, exception)| {
                format!(
                    "{} {}: no lock needs this exception; remove it from {EXCEPTIONS_FILE}",
                    exception.repository, exception.commit
                )
            }),
    );
    if failures.is_empty() {
        return Ok(());
    }
    Err(CiError::new(format!(
        "Cargo.lock pins that nothing keeps (pin a commit of the default branch or of a tag):\n{}",
        failures.join("\n")
    )))
}

fn kept(github: &dyn GitHub, pin: &Pin) -> Result<bool, CiError> {
    let repository = format!("/repos/{}", pin.repository);
    let comparison: Result<Comparison, CiError> = read(
        github,
        &format!("{repository}/compare/{}...HEAD?per_page=1", pin.commit),
    );
    match comparison {
        Ok(comparison) if matches!(comparison.status.as_str(), "ahead" | "identical") => {
            return Ok(true);
        }
        Ok(_) => {}
        Err(error) if error.is_missing() => {}
        Err(error) => return Err(error),
    }
    for page in 1.. {
        let tags: Vec<Tag> = read(
            github,
            &format!("{repository}/tags?per_page={TAGS_PER_PAGE}&page={page}"),
        )?;
        if tags
            .iter()
            .any(|tag| tag.commit.sha.eq_ignore_ascii_case(&pin.commit))
        {
            return Ok(true);
        }
        if tags.len() < TAGS_PER_PAGE {
            break;
        }
    }
    Ok(false)
}

fn read<T: serde::de::DeserializeOwned>(github: &dyn GitHub, path: &str) -> Result<T, CiError> {
    serde_json::from_str(&github.get(path)?)
        .map_err(|error| CiError::new(format!("cannot parse the answer of {path}: {error}")))
}

fn sources(
    checkout: &Checkout,
    host: &str,
    manifests: &[PathBuf],
) -> Result<BTreeSet<Source>, CiError> {
    let mut locks = BTreeMap::new();
    for manifest in manifests {
        if let Some((path, text)) = lock_of(checkout, manifest)? {
            locks.insert(path, text);
        }
    }
    let mut sources = BTreeSet::new();
    for (path, text) in locks {
        let lock: Lock = parse(&path, &text)?;
        sources.extend(
            lock.package
                .iter()
                .chain(&lock.patch.unused)
                .filter_map(|package| source(package.source.as_deref()?, host)),
        );
    }
    Ok(sources)
}

fn lock_of(checkout: &Checkout, manifest: &Path) -> Result<Option<(PathBuf, String)>, CiError> {
    let manifest = checkout.relative(manifest)?;
    for directory in manifest.ancestors().skip(1) {
        let path = directory.join("Cargo.lock");
        if let Some(text) = checkout.read(&path, LOCK_LIMIT)? {
            return Ok(Some((path, text)));
        }
    }
    Ok(None)
}

fn source(source: &str, server: &str) -> Option<Source> {
    let url = strip_prefix_ignoring_case(source, "git+")?;
    let (scheme, rest) = url.split_once("://")?;
    let (rest, commit) = rest.split_once('#').unwrap_or((rest, ""));
    let rest = rest.split_once('?').map_or(rest, |(rest, _)| rest);
    let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
    let host = authority.rsplit('@').next().unwrap_or(authority);
    let host = host.split(':').next().unwrap_or(host).trim_end_matches('.');
    let ssh = scheme.eq_ignore_ascii_case("ssh");
    let checked = host.eq_ignore_ascii_case(server)
        || ssh
            && strip_prefix_ignoring_case(host, "ssh.")
                .is_some_and(|host| host.eq_ignore_ascii_case(server));
    checked.then(|| Source {
        path: path.trim_matches('/').to_owned(),
        commit: commit.to_owned(),
    })
}

fn pins(sources: &BTreeSet<Source>, owner: &str) -> Result<BTreeSet<Pin>, CiError> {
    let mut pins = BTreeSet::new();
    for source in sources {
        let first = source.path.split('/').next().unwrap_or_default();
        if !first.eq_ignore_ascii_case(owner) && !first.contains('%') {
            continue;
        }
        let path = &source.path;
        let path = path
            .len()
            .checked_sub(".git".len())
            .and_then(|end| path.split_at_checked(end))
            .filter(|(_, suffix)| suffix.eq_ignore_ascii_case(".git"))
            .map_or(path.as_str(), |(path, _)| path);
        let repository = Repo::parse(path)
            .map_err(|error| error.context("cannot check a git pin of a Cargo.lock"))?;
        if source.commit.len() != COMMIT_DIGITS
            || !source.commit.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            return Err(CiError::new(format!(
                "cannot check a git pin of a Cargo.lock: {repository} is not locked to a full commit, got `{}`",
                source.commit
            )));
        }
        pins.insert(Pin {
            repository: repository.to_string(),
            commit: source.commit.to_ascii_lowercase(),
        });
    }
    Ok(pins)
}

fn strip_prefix_ignoring_case<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let (head, tail) = text.split_at_checked(prefix.len())?;
    head.eq_ignore_ascii_case(prefix).then_some(tail)
}

fn exceptions(checkout: &Checkout) -> Result<Vec<Exception>, CiError> {
    let path = Path::new(EXCEPTIONS_FILE);
    let Some(text) = checkout.read(path, EXCEPTIONS_LIMIT)? else {
        return Ok(Vec::new());
    };
    let file: Exceptions = parse(path, &text)?;
    for exception in &file.exception {
        if !is_date(&exception.expires) || exception.reason.trim().is_empty() {
            return Err(CiError::new(format!(
                "{EXCEPTIONS_FILE}: {} {} needs a reason and an expires date written YYYY-MM-DD",
                exception.repository, exception.commit
            )));
        }
    }
    Ok(file.exception)
}

fn parse<T: serde::de::DeserializeOwned>(path: &Path, text: &str) -> Result<T, CiError> {
    toml::from_str(text).map_err(|error| {
        CiError::new(format!(
            "cannot parse {}: {}",
            path.display(),
            error.message()
        ))
    })
}

fn is_date(text: &str) -> bool {
    let number = |part: &str| {
        part.bytes()
            .all(|byte| byte.is_ascii_digit())
            .then(|| part.parse::<u64>().ok())
            .flatten()
    };
    let mut parts = text.split('-');
    let (Some(year), Some(month), Some(day), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    let (4, 2, 2) = (year.len(), month.len(), day.len()) else {
        return false;
    };
    let (Some(year), Some(month), Some(day)) = (number(year), number(month), number(day)) else {
        return false;
    };
    (1..=12).contains(&month) && (1..=month_length(year, month)).contains(&day)
}

fn leap(year: u64) -> bool {
    year.is_multiple_of(4) && !year.is_multiple_of(100) || year.is_multiple_of(400)
}

fn month_length(year: u64, month: u64) -> u64 {
    let length = (1..).zip(MONTHS).find(|(index, _)| *index == month);
    length.map_or(0, |(_, length)| length) + u64::from(month == 2 && leap(year))
}

fn expired(today: &str, expires: &str) -> bool {
    today > expires
}

fn today() -> Result<String, CiError> {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| CiError::new("the system clock is before 1970"))?
        .as_secs();
    Ok(date_of(seconds / SECONDS_PER_DAY))
}

fn date_of(days_since_1970: u64) -> String {
    let mut days = days_since_1970;
    let mut year = 1970;
    while days >= 365 + u64::from(leap(year)) {
        days -= 365 + u64::from(leap(year));
        year += 1;
    }
    let mut month = 1;
    while days >= month_length(year, month) {
        days -= month_length(year, month);
        month += 1;
    }
    format!("{year:04}-{month:02}-{:02}", days + 1)
}

#[cfg(test)]
mod tests {
    use super::{date_of, expired};

    #[test]
    fn an_exception_holds_through_its_day_and_ends_the_next() {
        for (day, date, next) in [
            (20_819, "2027-01-01", "2027-01-02"),
            (19_782, "2024-02-29", "2024-03-01"),
            (20_453, "2025-12-31", "2026-01-01"),
        ] {
            assert_eq!(date_of(day), date);
            assert!(!expired(&date_of(day), date));
            assert_eq!(date_of(day + 1), next);
            assert!(expired(&date_of(day + 1), date));
        }
    }
}
