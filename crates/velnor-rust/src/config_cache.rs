// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde::Deserialize;
use velnor_model::{MbxMode, MbxRemote, MbxStore, RepoView, RustCiConfig, RustRoot};

use crate::config::CONFIG_PATH;
use crate::error::{DetectError, Reason};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawCache {
    mbx_remote: Option<String>,
    mbx: Option<bool>,
}

pub(crate) fn mbx_remote(raw: Option<&RawCache>) -> Result<MbxRemote, Reason> {
    match raw.and_then(|cache| cache.mbx_remote.as_deref()) {
        None => Ok(MbxRemote::Off),
        Some("github-actions") => Ok(MbxRemote::GithubActions),
        Some("cluster") => Ok(MbxRemote::Cluster),
        Some(other) => Err(Reason::InvalidValue {
            key: "cache.mbx_remote",
            value: other.to_owned(),
        }),
    }
}

/// Resolves `[cache] mbx_remote` / `mbx` together with the top-level `mbx_remote`
/// and `mbx` aliases. Writing both spellings is refused: one setting, one place.
pub(crate) fn mbx_settings(
    raw: Option<&RawCache>,
    top_level_remote: Option<&str>,
    top_level_mbx: Option<&str>,
    shared_store: Option<bool>,
) -> Result<(MbxRemote, MbxStore, MbxMode), Reason> {
    if raw.is_some_and(|cache| cache.mbx_remote.is_some()) && top_level_remote.is_some() {
        return Err(Reason::InvalidValue {
            key: "mbx_remote",
            value: "set either top-level `mbx_remote` or `cache.mbx_remote`, not both".to_owned(),
        });
    }
    if raw.is_some_and(|cache| cache.mbx.is_some()) && top_level_mbx.is_some() {
        return Err(Reason::InvalidValue {
            key: "mbx",
            value: "set either top-level `mbx` or `cache.mbx`, not both".to_owned(),
        });
    }
    let remote = match top_level_remote {
        Some(text) => crate::config_v30::mbx_remote(Some(text))?.unwrap_or(MbxRemote::Off),
        None => mbx_remote(raw)?,
    };
    let store = shared_store.unwrap_or(false).into();
    let mode = match top_level_mbx {
        Some(text) => crate::config_v30::mbx_mode(Some(text))?.unwrap_or(MbxMode::Default),
        None => match raw.and_then(|cache| cache.mbx) {
            None => MbxMode::Default,
            Some(true) => MbxMode::Required,
            Some(false) => MbxMode::Off,
        },
    };
    if mode == MbxMode::Off {
        if top_level_mbx.is_some() && remote != MbxRemote::Off {
            return Err(Reason::MbxOffConflict("mbx_remote"));
        }
        if remote != MbxRemote::Off {
            return Err(Reason::MbxOffConflict("cache.mbx_remote"));
        }
        if store == MbxStore::Shared {
            return Err(Reason::MbxOffConflict("mbx_shared_store"));
        }
    }
    Ok((remote, store, mode))
}

pub(crate) fn private_sources(
    view: &RepoView,
    roots: &[RustRoot],
    config: &RustCiConfig,
) -> Result<Option<String>, DetectError> {
    let cause = crate::private_sources::private_cause(view, config, roots).or_else(|| {
        (config.private_sources.is_some()
            && !crate::private_sources::declared_public(config).is_empty())
        .then(|| {
            "[private_sources] credentials can fetch a private submodule of a [public_sources] repository"
                .to_owned()
        })
    });
    match (config.mbx_remote, cause.as_deref()) {
        (MbxRemote::GithubActions | MbxRemote::Cluster, Some(cause)) => Err(DetectError::invalid(
            &CONFIG_PATH,
            Reason::MbxRemotePrivate(cause.to_owned()),
        )),
        _ => Ok(cause.map(|cause| crate::private_sources::note(&cause))),
    }
}

pub(crate) fn mbx_settings_for(
    raw: &crate::config::RawConfig,
) -> Result<(MbxRemote, MbxStore, MbxMode), Reason> {
    mbx_settings(
        raw.cache.as_ref(),
        raw.mbx_remote.as_deref(),
        raw.mbx.as_deref(),
        raw.mbx_shared_store,
    )
}
