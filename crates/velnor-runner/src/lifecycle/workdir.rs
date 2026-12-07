// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs::Permissions;
use std::io::{Error, ErrorKind};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use super::logs::LogFiles;
use super::{LifecycleError, RunJitOptions, Stage};
use crate::exec::private::{PRIVATE_DIR_MODE, create_dir_with_mode};
use crate::exec::{RunOptions, SHARED_DIR_MODE};

#[derive(Debug)]
pub(super) struct WorkDirs {
    root: PathBuf,
    logs: PathBuf,
    temp_root: PathBuf,
    created_root: bool,
    temp_created: bool,
    pub(super) run: RunOptions,
}

fn work_dir_error(path: &Path, source: Error) -> LifecycleError {
    LifecycleError::WorkDir {
        path: path.to_path_buf(),
        source,
    }
}

fn absolute(path: &Path) -> Result<PathBuf, LifecycleError> {
    std::path::absolute(path).map_err(|source| work_dir_error(path, source))
}

async fn remove_dir(directory: &Path) -> std::io::Result<()> {
    match tokio::fs::remove_dir_all(directory).await {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

async fn fresh_dir(directory: &Path, mode: u32) -> std::io::Result<()> {
    remove_dir(directory).await?;
    create_dir_with_mode(directory, mode).await?;
    tokio::fs::set_permissions(directory, Permissions::from_mode(mode)).await
}

async fn ensure_private_directory(directory: &Path) -> std::io::Result<()> {
    match tokio::fs::create_dir(directory).await {
        Ok(()) => {}
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error),
    }
    let metadata = tokio::fs::symlink_metadata(directory).await?;
    if !metadata.file_type().is_dir() {
        return Err(Error::new(
            ErrorKind::InvalidInput,
            "the temp parent must be a directory",
        ));
    }
    tokio::fs::set_permissions(directory, Permissions::from_mode(PRIVATE_DIR_MODE)).await
}

impl WorkDirs {
    pub(super) fn resolve(
        options: &RunJitOptions,
        agent_name: &str,
    ) -> Result<Self, LifecycleError> {
        let root = absolute(&options.work_dir)?;
        let logs = LogFiles::dir_of(&root);
        let tool_cache = match &options.tool_cache {
            Some(path) => absolute(path)?,
            None => root.join("_tool"),
        };
        let temp_root = root.join("temp");
        let run = RunOptions {
            workspace: root.join("workspace"),
            temp: temp_root.join(uuid::Uuid::new_v4().to_string()),
            tool_cache,
            runner_name: agent_name.to_owned(),
            os: options.os,
        };
        Ok(Self {
            root,
            logs,
            temp_root,
            created_root: false,
            temp_created: false,
            run,
        })
    }

    pub(super) async fn prepare(
        &mut self,
        options: &RunJitOptions,
    ) -> Result<Option<LogFiles>, LifecycleError> {
        let exists = tokio::fs::try_exists(&self.root)
            .await
            .map_err(|source| work_dir_error(&self.root, source))?;
        if !exists {
            create_dir_with_mode(&self.root, SHARED_DIR_MODE)
                .await
                .map_err(|source| work_dir_error(&self.root, source))?;
            self.created_root = true;
            tokio::fs::set_permissions(&self.root, Permissions::from_mode(SHARED_DIR_MODE))
                .await
                .map_err(|source| work_dir_error(&self.root, source))?;
        }
        let workspace = tokio::select! {
            biased;
            () = options.shutdown.cancelled() => return Ok(None),
            workspace = fresh_dir(&self.run.workspace, SHARED_DIR_MODE) => workspace,
        };
        workspace.map_err(|source| work_dir_error(&self.run.workspace, source))?;
        options.stage_hook.reached(Stage::WorkspaceReady);
        ensure_private_directory(&self.temp_root)
            .await
            .map_err(|source| work_dir_error(&self.temp_root, source))?;
        tokio::fs::create_dir(&self.run.temp)
            .await
            .map_err(|source| work_dir_error(&self.run.temp, source))?;
        self.temp_created = true;
        tokio::fs::set_permissions(
            &self.run.temp,
            Permissions::from_mode(PRIVATE_DIR_MODE),
        )
            .await
            .map_err(|source| work_dir_error(&self.run.temp, source))?;
        if options.shutdown.is_cancelled() {
            return Ok(None);
        }
        fresh_dir(&self.logs, PRIVATE_DIR_MODE)
            .await
            .map_err(|source| work_dir_error(&self.logs, source))?;
        if options.shutdown.is_cancelled() {
            return Ok(None);
        }
        options.stage_hook.reached(Stage::Prepared);
        Ok(Some(LogFiles::at(self.logs.clone())))
    }

    pub(super) async fn remove(&self) {
        if let Err(error) = remove_dir(&self.run.workspace).await {
            eprintln!("warning: remove {}: {error}", self.run.workspace.display());
        }
        self.remove_temp().await;
        if let Err(error) = remove_dir(&self.logs).await {
            eprintln!("warning: remove {}: {error}", self.logs.display());
        }
        if self.created_root {
            let _ = tokio::fs::remove_dir(&self.root).await;
        }
    }

    pub(super) async fn remove_temp(&self) {
        if !self.temp_created {
            return;
        }
        if let Err(error) = remove_dir(&self.run.temp).await {
            eprintln!("warning: remove {}: {error}", self.run.temp.display());
        }
    }
}
