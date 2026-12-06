// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::ReleaseTarget;
use crate::bundle::safe_path;
use crate::error::ReleaseError;
use crate::plan::ReleaseFiles;
use crate::velnor_config::{Binary, Libc, parse, refuse_expressions};

pub(crate) fn build_setup(
    package: &str,
    value: Option<String>,
    platforms: &[ReleaseTarget],
    libc: Libc,
) -> Result<Option<String>, ReleaseError> {
    let Some(path) = value else {
        return Ok(None);
    };
    refuse_expressions("binaries.build_setup", &[&path])?;
    if !safe_path(&path) || path.contains("..") {
        return Err(ReleaseError::InvalidBuildSetup {
            package: package.to_owned(),
            value: path,
        });
    }
    if platforms.iter().all(|platform| !platform.is_linux()) {
        return Err(ReleaseError::BuildSetupNeedsLinux {
            package: package.to_owned(),
        });
    }
    if libc == Libc::Musl {
        return Err(ReleaseError::BuildSetupNeedsGnu {
            package: package.to_owned(),
        });
    }
    Ok(Some(path))
}

pub(crate) fn check_tracked(binary: &Binary, files: &ReleaseFiles) -> Result<(), ReleaseError> {
    let Some(path) = &binary.build_setup else {
        return Ok(());
    };
    let regular = files
        .git_tracked_paths
        .as_ref()
        .is_some_and(|tracked| tracked.contains(path))
        && !files.symlinks.contains(path)
        && !files.gitlinks.contains(path);
    if regular {
        Ok(())
    } else {
        Err(ReleaseError::BuildSetupNotTracked {
            package: binary.package.clone(),
            value: path.clone(),
        })
    }
}

#[must_use]
pub fn build_setup_paths(files: &ReleaseFiles) -> Vec<String> {
    let Ok(config) = parse(files.release_toml.as_deref()) else {
        return Vec::new();
    };
    let mut paths: Vec<String> = config
        .binaries
        .into_iter()
        .filter_map(|binary| binary.build_setup)
        .collect();
    paths.sort();
    paths.dedup();
    paths
}
