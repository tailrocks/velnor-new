// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::Deserialize;
use velnor_rust::{METADATA_PATH, recorded_roots};

use crate::cli::FetchArgs;
use crate::error::CiError;
use crate::github::{GitHub, Repo};

use super::fetch::{Access, api_url};
use super::fetch_pin_exceptions::{EXCEPTIONS_FILE, Exception, exceptions, expired, today};
use super::fetch_pin_files::Checkout;
use super::fetch_server::Server;
use super::http::{DEFAULT_TIMEOUT, HttpGitHub, StrictGitHub};
use super::inputs_batch::listed_manifests;

const OWNER_VARIABLE: &str = "GITHUB_REPOSITORY_OWNER";
const LOCK_LIMIT: u64 = 16 * 1024 * 1024;
const METADATA_LIMIT: u64 = 16 * 1024 * 1024;
const COMMIT_DIGITS: usize = 40;
const TAGS_PER_PAGE: usize = 100;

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

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Source {
    path: String,
    commit: String,
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Pin {
    pub(super) repository: String,
    pub(super) commit: String,
}

#[derive(Deserialize)]
struct Installation {
    repositories: Vec<Accessible>,
}

#[derive(Deserialize)]
struct Accessible {
    full_name: String,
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
    let elsewhere = if exceptions.is_empty() {
        BTreeSet::new()
    } else {
        recorded_sources(&checkout, host)?
    };
    let owners = owners(github, sources.union(&elsewhere), owner)?;
    let fetched = pins(&sources, &owners)?;
    let others = pins(&elsewhere, &owners)?;
    let today = today()?;
    let mut used = BTreeSet::new();
    let mut failures = Vec::new();
    for pin in &fetched {
        if kept(github, pin)? {
            continue;
        }
        let repository = &pin.repository;
        let exception = exceptions
            .iter()
            .enumerate()
            .find(|(_, exception)| exception.names(pin));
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
    let unused: Vec<&Exception> = exceptions
        .iter()
        .enumerate()
        .filter(|(index, _)| !used.contains(index))
        .map(|(_, exception)| exception)
        .collect();
    failures.extend(stale(&fetched, &others, &unused));
    if failures.is_empty() {
        return Ok(());
    }
    Err(CiError::new(format!(
        "Cargo.lock pins that nothing keeps (pin a commit of the default branch or of a tag):\n{}",
        failures.join("\n")
    )))
}

fn owners<'a>(
    github: &dyn GitHub,
    sources: impl Iterator<Item = &'a Source>,
    consumer: String,
) -> Result<Vec<String>, CiError> {
    let mut owners = vec![consumer];
    let mut sources = sources;
    if sources.any(|source| !source.owned_by(&owners)) {
        let path = "/installation/repositories?per_page=1";
        let installation: Installation = read(github, path)?;
        let full_name = installation
            .repositories
            .first()
            .map(|repository| repository.full_name.as_str())
            .ok_or_else(|| {
                CiError::new(format!(
                    "{path} names no repository, so the owner of the private sources is unknown"
                ))
            })?;
        let repository = Repo::parse(full_name).map_err(|error| error.context(path))?;
        let repository = repository.to_string();
        let (private, _) = repository.split_once('/').ok_or_else(|| {
            CiError::new(format!(
                "{path} names no repository, so the owner of the private sources is unknown"
            ))
        })?;
        owners.push(private.to_owned());
    }
    Ok(owners)
}

fn recorded_sources(checkout: &Checkout, host: &str) -> Result<BTreeSet<Source>, CiError> {
    let Some(text) = checkout.read(Path::new(METADATA_PATH.as_str()), METADATA_LIMIT)? else {
        return Ok(BTreeSet::new());
    };
    let roots: Vec<PathBuf> = recorded_roots(Some(text.as_bytes()))
        .map_err(|error| CiError::new(error.to_string()))?
        .iter()
        .map(|root| PathBuf::from(root.as_str()))
        .collect();
    sources(checkout, host, &roots)
}

fn stale(fetched: &BTreeSet<Pin>, elsewhere: &BTreeSet<Pin>, unused: &[&Exception]) -> Vec<String> {
    unused
        .iter()
        .filter(|exception| {
            fetched.iter().any(|pin| exception.names(pin))
                || !elsewhere.iter().any(|pin| exception.names(pin))
        })
        .map(|exception| {
            format!(
                "{} {}: no lock needs this exception; remove it from {EXCEPTIONS_FILE}",
                exception.repository, exception.commit
            )
        })
        .collect()
}

impl Source {
    fn owned_by(&self, owners: &[String]) -> bool {
        let first = self.path.split('/').next().unwrap_or_default();
        first.contains('%') || owners.iter().any(|owner| first.eq_ignore_ascii_case(owner))
    }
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

fn pins(sources: &BTreeSet<Source>, owners: &[String]) -> Result<BTreeSet<Pin>, CiError> {
    let mut pins = BTreeSet::new();
    for source in sources {
        if !source.owned_by(owners) {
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

pub(super) fn parse<T: serde::de::DeserializeOwned>(path: &Path, text: &str) -> Result<T, CiError> {
    toml::from_str(text).map_err(|error| {
        CiError::new(format!(
            "cannot parse {}: {}",
            path.display(),
            error.message()
        ))
    })
}
