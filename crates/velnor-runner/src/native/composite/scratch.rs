// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::ffi::OsStr;

use crate::exec::ExecError;
use crate::job_path::PinnedTemp;

pub(super) fn create(
    temp: &PinnedTemp,
    scratch: &[(&str, &str)],
) -> Result<Vec<(String, String)>, ExecError> {
    let mut private = Vec::with_capacity(scratch.len());
    for (variable, name) in scratch {
        let path = temp.control_shown().join(name);
        temp.control_dir()
            .create_replacing(OsStr::new(name))
            .map_err(|source| ExecError::io(format!("write {}", path.display()), source))?;
        private.push(((*variable).to_owned(), path.to_string_lossy().into_owned()));
    }
    Ok(private)
}
