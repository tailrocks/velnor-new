// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use super::crates_mirror_mode::{self, Proof};
use super::crates_mirror_receipt::Observation;
use crate::provenance::MirrorIdentity;

pub(crate) fn resolve() -> Option<Option<MirrorIdentity>> {
    let wrapper = std::env::var_os("VELNOR_CARGO_WRAPPER").filter(|v| !v.is_empty());
    let wrapper = wrapper.as_deref().map(Path::new);
    let config = std::env::var_os("VELNOR_CARGO_CONFIG");
    let setting = std::env::var_os("VELNOR_CRATES_MIRROR");
    let disabled = setting.as_deref() == Some(std::ffi::OsStr::new("off"));
    match crates_mirror_mode::proof(
        wrapper,
        &std::env::current_exe().ok()?,
        config.as_deref(),
        disabled,
    )? {
        Proof::Plain => Some(None),
        Proof::Managed {
            config,
            config_digest,
            helper_digest,
        } if setting.as_deref().is_none_or(|value| value.is_empty()) => {
            Some(Some(MirrorIdentity::Managed {
                wrapper: wrapper?.to_str()?.to_owned(),
                config: config.to_str()?.to_owned(),
                config_digest,
                helper_digest,
            }))
        }
        Proof::Managed { .. } => None,
    }
}

pub(super) fn matches(
    observation: Observation,
    identity: &MirrorIdentity,
    cwd: &Path,
    home: &Path,
    argv: &[String],
) -> bool {
    let MirrorIdentity::Managed {
        config,
        config_digest,
        helper_digest,
        ..
    } = identity;
    observation.config == Path::new(config)
        && observation.config_digest == *config_digest
        && observation.helper_digest == *helper_digest
        && observation.cwd == cwd
        && observation.cargo_home == home
        && observation.args == argv.get(1..).unwrap_or_default()
        && resolve().as_ref() == Some(&Some(identity.clone()))
}
