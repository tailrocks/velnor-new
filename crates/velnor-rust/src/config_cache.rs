// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{MbxMode, MbxRemote, MbxStore, RepoView, RustCiConfig, RustRoot};

use crate::config::CONFIG_PATH;
use crate::error::{DetectError, Reason};

pub(crate) fn mbx_settings(
    remote_text: Option<&str>,
    mode_text: Option<&str>,
    shared_store: Option<bool>,
) -> Result<(MbxRemote, MbxStore, MbxMode), Reason> {
    let remote = crate::config_v30::mbx_remote(remote_text)?.unwrap_or(MbxRemote::Off);
    let store = shared_store.unwrap_or(false).into();
    let mode = crate::config_v30::mbx_mode(mode_text)?.unwrap_or(MbxMode::Default);
    if mode == MbxMode::Off {
        if remote != MbxRemote::Off {
            return Err(Reason::MbxOffConflict("mbx_remote"));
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
        raw.mbx_remote.as_deref(),
        raw.mbx.as_deref(),
        raw.mbx_shared_store,
    )
}
