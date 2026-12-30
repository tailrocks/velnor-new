// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::error::CiError;

use super::crates_mirror_args::with_mirror_config;
use super::fetch::Access;

pub(super) fn run_fetches(
    cargo: &Path,
    environment: &[(OsString, OsString)],
    mirror: Option<&Path>,
    manifests: &[PathBuf],
    (neutral, access): (&Path, Access<'_>),
) -> Result<(), CiError> {
    for manifest in manifests {
        let mut command = Command::new(cargo);
        command
            .env_clear()
            .envs(environment.iter().map(|(k, v)| (k, v)));
        let directory = manifest
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty());
        let mut arguments: Vec<OsString> = vec!["fetch".into(), "--locked".into()];
        let cargo_home = environment
            .iter()
            .find(|(name, _)| name == "CARGO_HOME")
            .map_or_default(|(_, home)| PathBuf::from(home));
        let checkout = directory.unwrap_or(Path::new("."));
        let neutralised = super::fetch_credentials::neutralise(&[checkout, neutral], &cargo_home)?;
        if matches!(access, Access::Anonymous) {
            super::fetch_credentials::refuse_tokens_in_reach(checkout, &cargo_home)?;
            if let Some(directory) = directory {
                command.current_dir(directory);
            }
            arguments.extend([
                "--manifest-path".into(),
                manifest.file_name().unwrap_or(manifest.as_os_str()).into(),
            ]);
        } else {
            let absolute = std::fs::canonicalize(manifest)
                .or_else(|_| std::path::absolute(manifest))
                .map_err(|e| CiError::new(format!("cannot resolve {}: {e}", manifest.display())))?;
            command.current_dir(neutral);
            arguments.extend(["--manifest-path".into(), absolute.into()]);
        }
        command.envs(neutralised.environment.iter().map(|(k, v)| (k, v)));
        if matches!(access, Access::Offline) {
            arguments.push("--offline".into());
        } else {
            arguments.extend(["--config".into(), "net.offline=false".into()]);
        }
        for config in &neutralised.config {
            arguments.extend(["--config".into(), config.into()]);
        }
        command.args(match mirror {
            Some(mirror) => with_mirror_config(mirror.as_os_str(), arguments),
            None => arguments,
        });
        let status = command
            .status()
            .map_err(|e| CiError::new(format!("cannot run {}: {e}", cargo.display())))?;
        if !status.success() {
            let why = access.hint();
            return Err(CiError::new(format!(
                "cargo fetch for {} failed with {status}{}{why}",
                manifest.display(),
                if why.is_empty() { "" } else { "; " }
            )));
        }
    }
    Ok(())
}
