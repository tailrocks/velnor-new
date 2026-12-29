// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
// SPDX-FileContributor: tailrocks/velnor-legacy@1b9fc0388925d21ff44ba1be5027684c38c8e4c9 crates/velnor-runner/src/command_files.rs

use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};

use rustix::io::{Errno, FdFlags, fcntl_setfd};
use tokio::io::AsyncReadExt;
use uuid::Uuid;

use super::env_parse::parse;
use super::lines::split_lines;
use super::output::Output;
use super::{AnnotationLevel, ExecError};
use crate::job_path::{JobRoots, PinnedDir, PinnedTemp};

const DIRECTORY: &str = "_runner_file_commands";
const SUMMARY_DIRECTORY: &str = "step_summary";
const FILE_LIMIT: usize = 1 << 20;

#[derive(Debug)]
struct CommandFile {
    name: OsString,
    handle: File,
}

#[derive(Debug)]
pub(super) struct FileCommands {
    directory: PinnedDir,
    base: PathBuf,
    env: CommandFile,
    output: CommandFile,
    path: CommandFile,
    summary: CommandFile,
}

#[derive(Debug, Default)]
pub(super) struct Collected {
    pub(super) env: Vec<(String, String)>,
    pub(super) outputs: Vec<(String, String)>,
    pub(super) path: Vec<String>,
    pub(super) summary: Summary,
    pub(super) failures: Vec<String>,
}

#[derive(Debug, Default)]
pub(super) enum Summary {
    #[default]
    Empty,
    TooLarge,
    Text(String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Command,
    Summary,
}

fn invalid(message: String) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, message)
}

async fn read_bounded(file: tokio::fs::File, kind: Kind) -> std::io::Result<Vec<u8>> {
    let metadata = file.metadata().await?;
    if kind == Kind::Summary && metadata.len() == 0 {
        return Ok(Vec::new());
    }
    if !metadata.is_file() {
        return Err(invalid("not a regular file".to_owned()));
    }
    let mut bytes = Vec::new();
    file.take(FILE_LIMIT as u64 + 1)
        .read_to_end(&mut bytes)
        .await?;
    if kind == Kind::Command && bytes.len() > FILE_LIMIT {
        return Err(invalid(format!("larger than {FILE_LIMIT} bytes")));
    }
    Ok(bytes)
}

async fn read_raw(
    directory: &PinnedDir,
    name: &OsStr,
    shown: &Path,
    kind: Kind,
) -> Result<Vec<u8>, ExecError> {
    let read = match directory.open_read(name) {
        Ok(file) => read_bounded(tokio::fs::File::from_std(file), kind).await,
        Err(source) => Err(source),
    };
    let _ = directory.unlink(name);
    match read {
        Ok(bytes) => Ok(bytes),
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(source) if source.raw_os_error() == Some(Errno::LOOP.raw_os_error()) => {
            Err(ExecError::io(
                format!("read {}", shown.display()),
                invalid("not a regular file".to_owned()),
            ))
        }
        Err(source) => Err(ExecError::io(format!("read {}", shown.display()), source)),
    }
}

fn decode(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    text.strip_prefix('\u{feff}').unwrap_or(&text).to_owned()
}

async fn read_text(
    directory: &PinnedDir,
    name: &OsStr,
    shown: &Path,
    kind: Kind,
) -> Result<String, ExecError> {
    read_raw(directory, name, shown, kind)
        .await
        .map(|bytes| decode(&bytes))
}

pub(crate) async fn reject_malformed(
    directory: &PinnedDir,
    name: &str,
    shown: &Path,
) -> Result<(), ExecError> {
    let text = read_text(directory, OsStr::new(name), shown, Kind::Command).await?;
    parse(&text).1.map_or(Ok(()), Err)
}

pub(super) fn failure(context: &str, error: &ExecError) -> [String; 2] {
    [
        format!("Unable to process file command '{context}' successfully."),
        error.to_string(),
    ]
}

async fn pairs(
    directory: &PinnedDir,
    name: &OsStr,
    shown: &Path,
    context: &str,
    failures: &mut Vec<String>,
) -> Vec<(String, String)> {
    let text = match read_text(directory, name, shown, Kind::Command).await {
        Ok(text) => text,
        Err(error) => {
            failures.extend(failure(context, &error));
            return Vec::new();
        }
    };
    let (commands, error) = parse(&text);
    if let Some(error) = error {
        failures.extend(failure(context, &error));
    }
    commands
}

fn create_file(directory: &PinnedDir, base: &Path, kind: &str) -> Result<CommandFile, ExecError> {
    let name = format!("{kind}_{}", Uuid::new_v4());
    let shown = base.join(&name);
    let handle = directory
        .create_unique(OsStr::new(&name))
        .map_err(|source| ExecError::io(format!("write {}", shown.display()), source))?;
    fcntl_setfd(&handle, FdFlags::empty()).map_err(|source| {
        ExecError::io(
            format!("let the step inherit {}", shown.display()),
            source.into(),
        )
    })?;
    Ok(CommandFile {
        name: OsString::from(name),
        handle,
    })
}

fn command_path(file: &CommandFile) -> String {
    let descriptor = file.handle.as_raw_fd();
    #[cfg(target_os = "linux")]
    {
        format!("/proc/self/fd/{descriptor}")
    }
    #[cfg(not(target_os = "linux"))]
    {
        format!("/dev/fd/{descriptor}")
    }
}

impl FileCommands {
    pub(super) fn create(roots: &JobRoots) -> Result<Self, ExecError> {
        let temp = roots.temp_dir()?;
        let base = temp.shown().join(DIRECTORY);
        let directory = temp
            .dir()
            .open_child(DIRECTORY, true)
            .map_err(|source| ExecError::io(format!("create {}", base.display()), source))?;
        let env = create_file(&directory, &base, "env")?;
        let output = create_file(&directory, &base, "output")?;
        let path = create_file(&directory, &base, "path")?;
        let summary = create_file(&directory, &base, "summary")?;
        Ok(Self {
            directory,
            base,
            env,
            output,
            path,
            summary,
        })
    }

    pub(super) fn variables(&self) -> [(&'static str, String); 4] {
        [
            ("GITHUB_ENV", command_path(&self.env)),
            ("GITHUB_OUTPUT", command_path(&self.output)),
            ("GITHUB_PATH", command_path(&self.path)),
            ("GITHUB_STEP_SUMMARY", command_path(&self.summary)),
        ]
    }

    pub(super) async fn collect(self) -> Collected {
        let mut failures = Vec::new();
        let shown = |file: &CommandFile| self.base.join(&file.name);
        let env = pairs(
            &self.directory,
            &self.env.name,
            &shown(&self.env),
            "env",
            &mut failures,
        )
        .await;
        let outputs = pairs(
            &self.directory,
            &self.output.name,
            &shown(&self.output),
            "output",
            &mut failures,
        )
        .await;
        let path = match read_text(
            &self.directory,
            &self.path.name,
            &shown(&self.path),
            Kind::Command,
        )
        .await
        {
            Ok(text) => split_lines(&text)
                .filter(|line| !line.is_empty())
                .map(str::to_owned)
                .collect(),
            Err(error) => {
                failures.extend(failure("path", &error));
                Vec::new()
            }
        };
        let summary = match read_raw(
            &self.directory,
            &self.summary.name,
            &shown(&self.summary),
            Kind::Summary,
        )
        .await
        {
            Ok(bytes) if bytes.is_empty() => Summary::Empty,
            Ok(bytes) if bytes.len() > FILE_LIMIT => Summary::TooLarge,
            Ok(bytes) => Summary::Text(decode(&bytes)),
            Err(error) => {
                failures.extend(failure("step_summary", &error));
                Summary::Empty
            }
        };
        Collected {
            env,
            outputs,
            path,
            summary,
            failures,
        }
    }
}

pub(super) struct SavedSummary {
    pub(super) shown: PathBuf,
    pub(super) body: Vec<u8>,
}

pub(super) fn save_summary(
    temp: &PinnedTemp,
    summary: &Summary,
    out: &mut Output<'_>,
) -> Result<Option<SavedSummary>, ExecError> {
    let summary = match summary {
        Summary::Empty => return Ok(None),
        Summary::TooLarge => {
            out.annotate(
                AnnotationLevel::Error,
                format!("Step summary exceeds the {FILE_LIMIT} byte limit and was dropped."),
            );
            return Ok(None);
        }
        Summary::Text(text) => text,
    };
    let name = format!("{}.md", out.number);
    let shown = temp.shown().join(SUMMARY_DIRECTORY).join(&name);
    let directory = temp
        .dir()
        .open_child(SUMMARY_DIRECTORY, true)
        .map_err(|source| ExecError::io(format!("create {}", shown.display()), source))?;
    let body: String = summary
        .split_inclusive('\n')
        .map(|line| out.masker.mask(line))
        .collect();
    let mut file = directory
        .create_replacing(OsStr::new(&name))
        .map_err(|source| ExecError::io(format!("write {}", shown.display()), source))?;
    std::io::Write::write_all(&mut file, body.as_bytes())
        .and_then(|()| std::io::Write::flush(&mut file))
        .map_err(|source| ExecError::io(format!("write {}", shown.display()), source))?;
    Ok(Some(SavedSummary {
        shown,
        body: body.into_bytes(),
    }))
}
