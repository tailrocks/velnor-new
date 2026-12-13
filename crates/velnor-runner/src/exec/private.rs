// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs::Permissions;
use std::io::ErrorKind;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use tokio::fs::{DirBuilder, File, OpenOptions};
use tokio::io::AsyncWriteExt;

use super::ExecError;

pub(crate) const PRIVATE_DIR_MODE: u32 = 0o700;
pub(crate) const PRIVATE_FILE_MODE: u32 = 0o600;

async fn is_dir(path: &Path) -> bool {
    tokio::fs::metadata(path)
        .await
        .is_ok_and(|metadata| metadata.is_dir())
}

pub(crate) async fn create_dir_with_mode(path: &Path, mode: u32) -> std::io::Result<()> {
    let mut missing = Vec::new();
    for ancestor in path.ancestors() {
        if ancestor.as_os_str().is_empty() || is_dir(ancestor).await {
            break;
        }
        missing.push(ancestor);
    }
    for directory in missing.into_iter().rev() {
        match DirBuilder::new().mode(mode).create(directory).await {
            Ok(()) => {
                tokio::fs::set_permissions(directory, Permissions::from_mode(mode)).await?;
            }
            Err(error) if error.kind() == ErrorKind::AlreadyExists && is_dir(directory).await => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

pub(super) async fn create_dir(path: &Path) -> Result<(), ExecError> {
    create_dir_with_mode(path, PRIVATE_DIR_MODE)
        .await
        .map_err(|source| ExecError::io(format!("create {}", path.display()), source))
}

pub(super) async fn write_new(path: &Path, contents: &[u8]) -> Result<(), ExecError> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true).mode(PRIVATE_FILE_MODE);
    write_private(options, path, contents).await
}

pub(crate) async fn write_replacing(path: &Path, contents: &[u8]) -> Result<(), ExecError> {
    let mut options = OpenOptions::new();
    options
        .write(true)
        .create(true)
        .truncate(true)
        .mode(PRIVATE_FILE_MODE);
    write_private(options, path, contents).await
}

pub(crate) async fn append(path: &Path, contents: &[u8]) -> Result<(), ExecError> {
    let mut options = OpenOptions::new();
    options.append(true);
    let file = open(options, path).await?;
    write(file, path, contents).await
}

async fn write_private(
    options: OpenOptions,
    path: &Path,
    contents: &[u8],
) -> Result<(), ExecError> {
    let file = open(options, path).await?;
    file.set_permissions(Permissions::from_mode(PRIVATE_FILE_MODE))
        .await
        .map_err(|source| ExecError::io(format!("write {}", path.display()), source))?;
    write(file, path, contents).await
}

async fn open(options: OpenOptions, path: &Path) -> Result<File, ExecError> {
    options
        .open(path)
        .await
        .map_err(|source| ExecError::io(format!("write {}", path.display()), source))
}

async fn write(mut file: File, path: &Path, contents: &[u8]) -> Result<(), ExecError> {
    let context = || format!("write {}", path.display());
    file.write_all(contents)
        .await
        .map_err(|source| ExecError::io(context(), source))?;
    file.flush()
        .await
        .map_err(|source| ExecError::io(context(), source))
}
