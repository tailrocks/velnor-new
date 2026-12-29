// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
// SPDX-FileContributor: tailrocks/velnor-legacy@1b9fc0388925d21ff44ba1be5027684c38c8e4c9 crates/velnor-runner/src/command_files.rs

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use rustix::io::Errno;
use tokio::io::AsyncReadExt;
use uuid::Uuid;

use super::contexts::utf8;
use super::lines::split_lines;
use super::output::Output;
use super::{AnnotationLevel, ExecError};
use crate::job_path::{JobRoots, PinnedDir, PinnedTemp};

const DIRECTORY: &str = "_runner_file_commands";
const SUMMARY_DIRECTORY: &str = "step_summary";
const FILE_LIMIT: usize = 1 << 20;

#[derive(Debug)]
pub(super) struct FileCommands {
    directory: PinnedDir,
    base: PathBuf,
    env: OsString,
    output: OsString,
    path: OsString,
    summary: OsString,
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

fn create_file(directory: &PinnedDir, base: &Path, kind: &str) -> Result<OsString, ExecError> {
    let name = format!("{kind}_{}", Uuid::new_v4());
    directory
        .create_unique(OsStr::new(&name))
        .map_err(|source| ExecError::io(format!("write {}", base.join(&name).display()), source))?;
    Ok(OsString::from(name))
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

    pub(super) fn variables(&self) -> Result<[(&'static str, String); 4], ExecError> {
        let text = |name: &OsString| {
            let path = self.base.join(name);
            utf8("file command", &path).map(str::to_owned)
        };
        Ok([
            ("GITHUB_ENV", text(&self.env)?),
            ("GITHUB_OUTPUT", text(&self.output)?),
            ("GITHUB_PATH", text(&self.path)?),
            ("GITHUB_STEP_SUMMARY", text(&self.summary)?),
        ])
    }

    pub(super) async fn collect(self) -> Collected {
        let mut failures = Vec::new();
        let shown = |name: &OsString| self.base.join(name);
        let env = pairs(
            &self.directory,
            &self.env,
            &shown(&self.env),
            "env",
            &mut failures,
        )
        .await;
        let outputs = pairs(
            &self.directory,
            &self.output,
            &shown(&self.output),
            "output",
            &mut failures,
        )
        .await;
        let path = match read_text(
            &self.directory,
            &self.path,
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
            &self.summary,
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

fn entry(name: &str, value: &str, line: &str) -> Result<(String, String), ExecError> {
    if name.is_empty() {
        return Err(ExecError::FileCommand(format!(
            "Invalid format '{line}'. Name must not be empty"
        )));
    }
    Ok((name.to_owned(), value.to_owned()))
}

fn heredoc(
    contents: &str,
    index: &mut usize,
    name: &str,
    delimiter: &str,
    line: &str,
) -> Result<(String, String), ExecError> {
    if name.is_empty() || delimiter.is_empty() {
        return Err(ExecError::FileCommand(format!(
            "Invalid format '{line}'. Name must not be empty and delimiter must not be empty"
        )));
    }
    let start = *index;
    let mut end = *index;
    loop {
        let Some((body, newline)) = read_line(contents, index) else {
            return Err(ExecError::FileCommand(format!(
                "Invalid value. Matching delimiter not found '{delimiter}'"
            )));
        };
        if body == delimiter {
            return Ok((name.to_owned(), contents[start..end].to_owned()));
        }
        if !newline {
            return Err(ExecError::FileCommand(
                "Invalid value. EOF marker missing new line.".to_owned(),
            ));
        }
        end = *index - 1;
    }
}

fn read_line<'a>(contents: &'a str, index: &mut usize) -> Option<(&'a str, bool)> {
    if *index >= contents.len() {
        return None;
    }
    let start = *index;
    if let Some(offset) = contents[start..].find('\n') {
        *index = start + offset + 1;
        Some((&contents[start..start + offset], true))
    } else {
        *index = contents.len();
        Some((&contents[start..], false))
    }
}

fn parse(contents: &str) -> (Vec<(String, String)>, Option<ExecError>) {
    let mut commands = Vec::new();
    let error = parse_into(contents, &mut commands).err();
    (commands, error)
}

fn parse_into(contents: &str, commands: &mut Vec<(String, String)>) -> Result<(), ExecError> {
    let mut index = 0;
    while let Some((line, _)) = read_line(contents, &mut index) {
        if line.is_empty() {
            continue;
        }
        let equals = line.find('=');
        let marker = line.find("<<");
        if let (Some(equals), Some(marker)) = (equals, marker)
            && equals < marker
        {
            commands.push(entry(&line[..equals], &line[equals + 1..], line)?);
        } else if let Some((name, delimiter)) = line.split_once("<<") {
            commands.push(heredoc(contents, &mut index, name, delimiter, line)?);
        } else if let Some((name, value)) = line.split_once('=') {
            commands.push(entry(name, value, line)?);
        } else {
            return Err(ExecError::FileCommand(format!("Invalid format '{line}'")));
        }
    }
    Ok(())
}
