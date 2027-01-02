// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::io::Read;
use std::path::Path;

use rustix::fs::{FileType, OFlags, fstat};
use rustix::io::Errno;

use super::key::{ActivationDigest, ToolsKey, ToolsStoreKey};
use super::tools::Tools;
pub(super) use crate::broker::tools_index::{MAX_FILE, NAME, READY, Record as Index, decode};
use crate::exec::ExecError;

fn read_regular(
    tools: &Tools,
    relative: &Path,
    limit: u64,
    role: &str,
) -> Result<Option<Vec<u8>>, ExecError> {
    let descriptor = match tools.open_below(relative, OFlags::RDONLY | OFlags::NONBLOCK) {
        Ok(descriptor) => descriptor,
        Err(Errno::NOENT | Errno::LOOP | Errno::NOTDIR) => return Ok(None),
        Err(error) => {
            return Err(ExecError::io(
                format!("open {}", tools.real.join(relative).display()),
                error.into(),
            ));
        }
    };
    let shown = tools.real.join(relative);
    let stats = fstat(&descriptor)
        .map_err(|error| ExecError::io(format!("stat {}", shown.display()), error.into()))?;
    if FileType::from_raw_mode(stats.st_mode) != FileType::RegularFile {
        return Err(ExecError::Invalid(format!(
            "mise policy: {role} {} is not a regular file",
            shown.display()
        )));
    }
    if stats.st_size < 0 || stats.st_size.cast_unsigned() > limit {
        return Err(ExecError::Invalid(format!(
            "mise policy: {role} {} is too large",
            shown.display()
        )));
    }
    let mut file = std::fs::File::from(descriptor);
    let mut bytes = Vec::new();
    file.by_ref()
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| ExecError::io(format!("read {}", shown.display()), error))?;
    if u64::try_from(bytes.len()).is_ok_and(|len| len > limit) {
        return Err(ExecError::Invalid(format!(
            "mise policy: {role} {} is too large",
            shown.display()
        )));
    }
    Ok(Some(bytes))
}

pub(super) fn load(
    tools: &Tools,
    owner_hash: &str,
    tools_key: &ToolsKey,
    store_key: &ToolsStoreKey,
    activation: &ActivationDigest,
) -> Result<Option<Index>, ExecError> {
    let directory = crate::broker::tools_index::index_relative(owner_hash, tools_key.as_str());
    let Some(bytes) = read_regular(tools, &directory.join(NAME), MAX_FILE, "tools index")? else {
        return Ok(None);
    };
    let Some((index, digest)) = decode(&bytes) else {
        return Ok(None);
    };
    if index.store_key != store_key.as_str() || index.activation_digest != activation.as_str() {
        return Ok(None);
    }
    let Some(ready) = read_regular(tools, &directory.join(READY), 1024, "tools index marker")?
    else {
        return Ok(None);
    };
    let marker = String::from_utf8_lossy(&ready);
    if marker.trim() != digest {
        return Ok(None);
    }
    Ok(Some(index))
}
