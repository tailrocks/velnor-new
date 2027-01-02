// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::key::{ActivationDigest, ToolsStoreKey};
use crate::broker::{TrustedFacts, mirror_path};
use crate::exec::ExecError;
use crate::native::mise_committed::{read_committed_at, read_key_files_at};
use crate::native::mise_lock::{
    is_valid_mise_version, require_supported_directives, require_supported_keys,
};
use crate::native::mise_mbx::route;
use crate::native::mise_policy::require_supported_values;
use velnor_model::MisePlatform;

pub(crate) fn trusted_tools_identity(
    root: &std::path::Path,
    facts: &TrustedFacts,
    mise_version: &str,
) -> Result<(String, String), ExecError> {
    if !is_valid_mise_version(mise_version) {
        return Err(ExecError::Invalid(
            "mise policy: the mise version is not a supported version".to_owned(),
        ));
    }
    let mirror =
        mirror_path(root, facts).map_err(|error| ExecError::Invalid(format!("{error:#}")))?;
    let accepted = read_committed_at(&mirror, facts.sha.as_str())?;
    let config: toml::Table = accepted
        .config
        .parse()
        .map_err(|error| ExecError::Invalid(format!("mise.toml is not valid TOML: {error}")))?;
    let locked = config
        .get("settings")
        .and_then(toml::Value::as_table)
        .and_then(|settings| settings.get("lockfile"))
        .and_then(toml::Value::as_bool)
        == Some(true);
    if !locked {
        return Err(ExecError::Invalid(
            "mise policy: mise.toml does not set [settings] lockfile = true".to_owned(),
        ));
    }
    require_supported_keys(&config)?;
    require_supported_directives(&config)?;
    let lock: toml::Table = accepted
        .lock
        .parse()
        .map_err(|error| ExecError::Invalid(format!("mise.lock is not valid TOML: {error}")))?;
    require_supported_values(&config, &lock)?;
    let (_, stripped) = route(&accepted.config, &config, &lock)?;
    let accepted_config = stripped.unwrap_or(accepted.config);
    let activation = ActivationDigest::of(&accepted_config);
    let files = read_key_files_at(&mirror, facts.sha.as_str())?;
    let platform = MisePlatform::new(std::env::consts::OS, std::env::consts::ARCH).lock_key();
    let store_key = ToolsStoreKey::of(
        &platform,
        mise_version,
        files.lock.as_deref().map(str::as_bytes),
        files.rust_toolchain.as_deref().map(str::as_bytes),
    );
    Ok((
        store_key.as_str().to_owned(),
        activation.as_str().to_owned(),
    ))
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn test_tools_identity(
    mise_version: &str,
    config: &str,
    lock: Option<&str>,
    rust_toolchain: Option<&str>,
) -> (String, String) {
    let activation = ActivationDigest::of(config);
    let platform = MisePlatform::new(std::env::consts::OS, std::env::consts::ARCH).lock_key();
    let store_key = ToolsStoreKey::of(
        &platform,
        mise_version,
        lock.map(str::as_bytes),
        rust_toolchain.map(str::as_bytes),
    );
    (
        store_key.as_str().to_owned(),
        activation.as_str().to_owned(),
    )
}
