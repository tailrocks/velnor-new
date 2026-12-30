// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::io::Write;
use std::os::fd::OwnedFd;
use std::path::Path;

use rustix::fs::{Mode, fchmod};

use super::super::binary::nofollow::{create_below_at, create_file, remove_file, rename_within};
use crate::exec::ExecError;
use crate::job_path::PinnedTemp;

const STAGED: &str = "cargo.staged";
const SHIM: &str = "cargo";

fn failed(action: &str, path: &Path, source: std::io::Error) -> ExecError {
    ExecError::io(format!("{action} {}", path.display()), source)
}

fn stage(directory: &OwnedFd, shown: &Path, script: &str) -> Result<(), ExecError> {
    remove_file(directory, STAGED);
    let mut file = create_file(directory, STAGED)
        .map_err(|errno| failed("create", &shown.join(STAGED), errno.into()))?;
    file.write_all(script.as_bytes())
        .map_err(|error| failed("write", &shown.join(STAGED), error))?;
    fchmod(&file, Mode::from_raw_mode(0o755))
        .map_err(|errno| failed("chmod", &shown.join(STAGED), errno.into()))?;
    rename_within(directory, STAGED, SHIM)
        .map_err(|errno| failed("rename", &shown.join(STAGED), errno.into()))
}

pub(super) async fn publish(
    temp: &PinnedTemp,
    directory: &Path,
    script: String,
) -> Result<(), ExecError> {
    let relative = directory.strip_prefix(temp.control_shown()).map_err(|_| {
        ExecError::Invalid(format!(
            "mise policy: {} is outside {}",
            directory.display(),
            temp.control_shown().display()
        ))
    })?;
    let opened = create_below_at(
        temp.control_dir(),
        temp.control_shown(),
        relative,
        Mode::from_raw_mode(0o755),
    )?;
    let shown = directory.to_path_buf();
    tokio::task::spawn_blocking(move || stage(&opened, &shown, &script))
        .await
        .map_err(|error| {
            ExecError::Invalid(format!(
                "mise policy: writing the cargo shim failed: {error}"
            ))
        })?
}
