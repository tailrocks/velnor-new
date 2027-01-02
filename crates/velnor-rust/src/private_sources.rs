// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::helper_gates::HTTP_GIT_HELPER;
use velnor_model::{
    GitRepository, HelperRelease, RepoPath, RepoView, RepositoryIdentity, RustCiConfig, RustRoot,
};

use crate::error::{DetectError, Reason};
use crate::public_git::pinned_github;

use crate::roots::{CARGO_LOCK, effective_configs, reaches_a_check};
use crate::toml_file::table;

const PUBLIC_SOURCES: &[&str] = &[
    "registry+https://github.com/rust-lang/crates.io-index",
    "sparse+https://index.crates.io/",
];

const NOT_SAVED: &str =
    "base caches are not saved because this repository has private dependencies";
const PRIVATE_ONLY: &str = "base caches are restored and saved only while GitHub reports this repository private, because it has private dependencies";

/// The note that explains why the base caches are not saved.
pub(crate) fn note(cause: &str) -> String {
    format!("{NOT_SAVED} ({cause})")
}

#[must_use]
pub fn base_cache_note(facts: &velnor_model::RepoFacts) -> Option<String> {
    let note = facts.private_sources.as_ref()?;
    Some(if crate::base_cache::writes_base(facts) {
        note.replacen(NOT_SAVED, PRIVATE_ONLY, 1)
    } else {
        note.clone()
    })
}

/// The first reason the repository's dependencies are not proven public.
pub(crate) fn private_cause(
    view: &RepoView,
    config: &RustCiConfig,
    roots: &[RustRoot],
) -> Option<String> {
    let declared = declared_public(config);
    let locks = roots
        .iter()
        .map(|root| root.manifest.sibling(&CARGO_LOCK))
        .filter_map(|lock| {
            view.files
                .get(&lock)
                .map(|bytes| locked_source(&lock, bytes, declared))
        })
        .flatten();
    let configs = effective_configs(&view.files)
        .filter(|(path, _)| reaches_a_check(path, roots))
        .filter_map(|(path, bytes)| configured_source(path, bytes));
    locks.chain(configs).next()
}

pub(crate) fn refuse_locked_credentials(
    view: &RepoView,
    config: &RustCiConfig,
    roots: &[RustRoot],
) -> Result<(), DetectError> {
    if config.private_sources.is_none() {
        return Ok(());
    }
    match locked_credentials(view, roots) {
        Some((lock, name)) => Err(DetectError::invalid(
            &lock,
            Reason::LockedUrlCredentials(name),
        )),
        None => Ok(()),
    }
}

fn locked_credentials(view: &RepoView, roots: &[RustRoot]) -> Option<(RepoPath, String)> {
    roots.iter().find_map(|root| {
        let lock = root.manifest.sibling(&CARGO_LOCK);
        let document = table(view.files.get(&lock)?).ok()?;
        let name = document
            .get("package")
            .and_then(toml::Value::as_array)?
            .iter()
            .filter_map(toml::Value::as_table)
            .find_map(|package| {
                let source = package.get("source").and_then(toml::Value::as_str)?;
                let (scheme, tail) = source.strip_prefix("git+")?.split_once("://")?;
                let authority = tail.split('/').next().unwrap_or("");
                (scheme != "ssh" && authority.contains('@'))
                    .then(|| package.get("name").and_then(toml::Value::as_str))?
            })?;
        Some((lock, name.to_owned()))
    })
}

pub(crate) fn declared_public(config: &RustCiConfig) -> &[GitRepository] {
    config
        .public_sources
        .as_ref()
        .map_or(&[], |sources| sources.git.as_slice())
}

fn is_declared(source: &str, declared: &[GitRepository]) -> bool {
    pinned_github(source).is_some_and(|git| {
        declared
            .iter()
            .any(|known| known.matches(git.owner, git.name))
    })
}

fn locked_source(lock: &RepoPath, bytes: &[u8], declared: &[GitRepository]) -> Option<String> {
    let Ok(document) = table(bytes) else {
        return Some(format!("{lock} is unreadable"));
    };
    if document.contains_key("patch") {
        return Some(format!(
            "{lock} has patches whose sources are not proven public"
        ));
    }
    document
        .get("package")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(toml::Value::as_table)
        .find_map(|package| {
            let source = package.get("source").and_then(toml::Value::as_str)?;
            let name = package.get("name").and_then(toml::Value::as_str)?;
            (!PUBLIC_SOURCES.contains(&source) && !is_declared(source, declared))
                .then(|| format!("{lock} locks {name} from {source}"))
        })
}

fn configured_source(path: &RepoPath, bytes: &[u8]) -> Option<String> {
    let Ok(document) = table(bytes) else {
        return Some(format!("{path} is unreadable"));
    };
    ["registries", "source"]
        .into_iter()
        .find(|section| {
            document
                .get(*section)
                .and_then(toml::Value::as_table)
                .is_some_and(|entries| !entries.is_empty())
        })
        .map(|section| format!("{path} declares [{section}]"))
}

pub fn cacheable_private_lock(text: &str) -> Result<bool, crate::lock::LockError> {
    cacheable_lock(text, true)
}

fn cacheable_lock(text: &str, http: bool) -> Result<bool, crate::lock::LockError> {
    let lock = crate::cargo_lock::CargoLock::parse(text)?;
    Ok(lock.patch.is_none()
        && lock.packages.iter().all(|package| {
            package.source.as_deref().is_none_or(|source| {
                PUBLIC_SOURCES.contains(&source) || plain_git_source(source, http)
            })
        }))
}

fn plain_git_source(source: &str, http: bool) -> bool {
    let Some((scheme, tail)) = source
        .strip_prefix("git+")
        .and_then(|rest| rest.split_once("://"))
    else {
        return false;
    };
    let authority = tail.split('/').next().unwrap_or("");
    match (scheme, authority.split_once('@')) {
        ("https" | "ssh", None) => !authority.is_empty(),
        ("http", None) => http && !authority.is_empty(),
        ("ssh", Some((user, host))) => !user.contains(':') && !host.is_empty(),
        _ => false,
    }
}

pub(crate) fn only_private_git(
    view: &RepoView,
    roots: &[RustRoot],
    helper: Option<&HelperRelease>,
) -> Result<bool, DetectError> {
    let http = helper.is_some_and(|helper| helper.version().at_least(HTTP_GIT_HELPER));
    for root in roots {
        let path = root.manifest.sibling(&CARGO_LOCK);
        let Some(bytes) = view.files.get(&path) else {
            return Ok(false);
        };
        let text =
            std::str::from_utf8(bytes).map_err(|_| DetectError::invalid(&path, Reason::NotUtf8))?;
        let cacheable = cacheable_lock(text, http)
            .map_err(|error| DetectError::invalid(&path, Reason::CargoLock(error)))?;
        if !cacheable {
            return Ok(false);
        }
    }
    for (path, bytes) in
        effective_configs(&view.files).filter(|(path, _)| reaches_a_check(path, roots))
    {
        let text =
            std::str::from_utf8(bytes).map_err(|_| DetectError::invalid(path, Reason::NotUtf8))?;
        let cacheable = cacheable_config(text)
            .map_err(|error| DetectError::invalid(path, Reason::CargoLock(error)))?;
        if !cacheable {
            return Ok(false);
        }
    }
    Ok(true)
}

pub fn cacheable_config(text: &str) -> Result<bool, crate::lock::LockError> {
    let document: toml::Table = toml::from_str(text)
        .map_err(|error| crate::lock::LockError::new(error.message().to_owned()))?;
    Ok(![
        "source",
        "registries",
        "registry",
        "include",
        "patch",
        "paths",
    ]
    .iter()
    .any(|key| document.contains_key(*key)))
}

const PUBLIC_GIT_HOSTS: &[&str] = &["github.com", "gitlab.com", "codeberg.org", "bitbucket.org"];

pub(crate) fn private_suggestion(
    view: &RepoView,
    config: &RustCiConfig,
    roots: &[RustRoot],
) -> Option<String> {
    let mut notes = crate::public_advice::notes(view, config, roots);
    notes.extend(match &config.private_sources {
        Some(sources) => crate::private_lock::mismatch(view, sources, roots),
        None => looks_private(view, roots),
    });
    (!notes.is_empty()).then(|| notes.join("; "))
}

fn looks_private(view: &RepoView, roots: &[RustRoot]) -> Option<String> {
    let owner = match &view.repository {
        RepositoryIdentity::Named(name) => name.split('/').next().filter(|_| name.contains('/')),
        RepositoryIdentity::Unhosted => None,
    };
    let looking: Vec<(RepoPath, String, String)> =
        crate::private_lock::locked_packages(view, roots)
            .into_iter()
            .filter(|(_, _, source)| {
                pinned_github(source).is_none() && private_looking(source, owner)
            })
            .collect();
    if let Some((lock, name, _)) = looking
        .iter()
        .find(|(_, _, source)| crate::private_lock::github_repository(source).is_some())
    {
        return Some(format!(
            "{lock} locks {name} from a source that looks private; to build it, add a [private_sources] table to .velnor/rust-ci.toml with app_id = 'vars.<NAME>', private_key = 'secrets.<NAME>' and repositories = ['owner/name'] (see CONFIG.md)"
        ));
    }
    looking.first().map(|(lock, name, _)| {
        format!(
            "{lock} locks {name} from a source that looks private but is not a github.com repository; [private_sources] creates a GitHub App token for repositories on the workflow's GitHub server only, so it cannot authenticate this source unless GitHub Enterprise Server hosts it, and a cold fetch needs its credentials another way"
        )
    })
}

fn private_looking(source: &str, owner: Option<&str>) -> bool {
    if PUBLIC_SOURCES.contains(&source) {
        return false;
    }
    let Some(rest) = source.strip_prefix("git+") else {
        return source.starts_with("registry+") || source.starts_with("sparse+");
    };
    let Some((scheme, tail)) = rest.split_once("://") else {
        return true;
    };
    let authority = tail.split('/').next().unwrap_or("");
    if scheme != "ssh" && authority.contains('@') {
        return false;
    }
    let credentialed = scheme == "ssh";
    let host = authority.rsplit('@').next().unwrap_or("");
    credentialed || !PUBLIC_GIT_HOSTS.contains(&host) || same_owner(tail, owner)
}

fn same_owner(tail: &str, owner: Option<&str>) -> bool {
    owner.is_some_and(|owner| {
        tail.split('/')
            .nth(1)
            .is_some_and(|first| first.eq_ignore_ascii_case(owner))
    })
}
