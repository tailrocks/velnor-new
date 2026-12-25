// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Deserialize;

use crate::error::CiError;
use crate::github::GitHub;

const OWNER_VARIABLE: &str = "GITHUB_REPOSITORY_OWNER";
const EXCEPTIONS_FILE: &str = ".velnor/pin-exceptions.toml";
const GITHUB_SOURCES: &[&str] = &[
    "git+https://github.com/",
    "git+ssh://git@github.com/",
    "git+ssh://github.com/",
];
const TAGS_PER_PAGE: usize = 100;
const SECONDS_PER_DAY: u64 = 86_400;

#[derive(Deserialize)]
struct Lock {
    #[serde(default)]
    package: Vec<Package>,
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
struct Pin {
    owner: String,
    name: String,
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

pub(super) fn check(github: &dyn GitHub, manifests: &[PathBuf]) -> Result<(), CiError> {
    let exceptions = exceptions()?;
    let pins = pins(manifests)?;
    if pins.is_empty() && exceptions.is_empty() {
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
    let today = today()?;
    let mut used = BTreeSet::new();
    let mut failures = Vec::new();
    for pin in pins
        .iter()
        .filter(|pin| pin.owner.eq_ignore_ascii_case(&owner))
    {
        if kept(github, pin)? {
            continue;
        }
        let repository = format!("{}/{}", pin.owner, pin.name);
        let exception = exceptions.iter().enumerate().find(|(_, exception)| {
            exception.repository.eq_ignore_ascii_case(&repository)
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
    let repository = format!("/repos/{}/{}", pin.owner, pin.name);
    let comparison: Comparison = read(
        github,
        &format!("{repository}/compare/{}...HEAD?per_page=1", pin.commit),
    )?;
    if matches!(comparison.status.as_str(), "ahead" | "identical") {
        return Ok(true);
    }
    for page in 1.. {
        let tags: Vec<Tag> = read(
            github,
            &format!("{repository}/tags?per_page={TAGS_PER_PAGE}&page={page}"),
        )?;
        if tags.iter().any(|tag| tag.commit.sha == pin.commit) {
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

fn pins(manifests: &[PathBuf]) -> Result<BTreeSet<Pin>, CiError> {
    let locks: BTreeSet<PathBuf> = manifests.iter().filter_map(|path| lock_of(path)).collect();
    let mut pins = BTreeSet::new();
    for path in locks {
        let lock: Lock = parse(&path)?;
        pins.extend(
            lock.package
                .iter()
                .filter_map(|package| pin(package.source.as_deref()?)),
        );
    }
    Ok(pins)
}

fn lock_of(manifest: &Path) -> Option<PathBuf> {
    manifest
        .ancestors()
        .skip(1)
        .map(|directory| directory.join("Cargo.lock"))
        .find(|lock| lock.is_file())
}

fn pin(source: &str) -> Option<Pin> {
    let location = GITHUB_SOURCES
        .iter()
        .find_map(|prefix| strip_prefix_ignoring_case(source, prefix))?;
    let (location, commit) = location.split_once('#')?;
    let path = location.split_once('?').map_or(location, |(path, _)| path);
    let (owner, name) = path.trim_end_matches('/').split_once('/')?;
    Some(Pin {
        owner: owner.to_owned(),
        name: name.strip_suffix(".git").unwrap_or(name).to_owned(),
        commit: commit.to_owned(),
    })
}

fn strip_prefix_ignoring_case<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let (head, tail) = text.split_at_checked(prefix.len())?;
    head.eq_ignore_ascii_case(prefix).then_some(tail)
}

fn exceptions() -> Result<Vec<Exception>, CiError> {
    let path = Path::new(EXCEPTIONS_FILE);
    if !path.is_file() {
        return Ok(Vec::new());
    }
    let file: Exceptions = parse(path)?;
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

fn parse<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T, CiError> {
    let text = std::fs::read_to_string(path)
        .map_err(|error| CiError::new(format!("cannot read {}: {error}", path.display())))?;
    toml::from_str(&text)
        .map_err(|error| CiError::new(format!("cannot parse {}: {error}", path.display())))
}

fn is_date(text: &str) -> bool {
    text.len() == 10
        && text.bytes().enumerate().all(|(index, byte)| {
            if matches!(index, 4 | 7) {
                byte == b'-'
            } else {
                byte.is_ascii_digit()
            }
        })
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
    const MONTHS: [u64; 12] = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let leap =
        |year: u64| year.is_multiple_of(4) && !year.is_multiple_of(100) || year.is_multiple_of(400);
    let mut days = days_since_1970;
    let mut year = 1970;
    while days >= 365 + u64::from(leap(year)) {
        days -= 365 + u64::from(leap(year));
        year += 1;
    }
    let mut month = 1;
    for (index, length) in MONTHS.iter().enumerate() {
        let length = length + u64::from(index == 1 && leap(year));
        if days < length {
            break;
        }
        days -= length;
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
