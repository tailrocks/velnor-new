// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LintFault {
    ToolUnpinned(String),
    ToolAmbiguous {
        tool: String,
        keys: Vec<String>,
    },
    ToolFiltered {
        tool: String,
        platform: String,
    },
    ToolLockStale {
        tool: String,
        version: String,
    },
    TaskMissing(String),
    TaskFileSymlink {
        task: String,
        path: String,
    },
    TaskFileSubmodule {
        task: String,
        path: String,
    },
    TaskFileNotExecutable {
        task: String,
        path: String,
    },
    TaskToolUndeclared {
        task: String,
        tool: String,
    },
    TaskEdge {
        task: String,
        key: &'static str,
    },
    TaskFolderLink {
        task: String,
        path: String,
        kind: &'static str,
    },
    TaskNameColon {
        task: String,
        path: String,
    },
    TaskFileFiltered {
        task: String,
        path: String,
    },
    TaskDefinedTwice {
        task: String,
        path: String,
    },
    NodeRequired,
}

impl fmt::Display for LintFault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ToolUnpinned(tool) => write!(
                f,
                "lint needs {tool}, which mise.toml does not pin; pin it there and run `mise lock`"
            ),
            Self::ToolAmbiguous { tool, keys } => write!(
                f,
                "lint names {tool}, which matches {} in mise.toml; name one of them in full",
                keys.join(" and ")
            ),
            Self::ToolFiltered { tool, platform } => write!(
                f,
                "lint needs {tool}, but every request for it in mise.toml is filtered out by os on {platform}; pin a version that applies there"
            ),
            Self::ToolLockStale { tool, version } => write!(
                f,
                "mise.lock has no entry for {tool} at {version}; run `mise lock`"
            ),
            Self::TaskMissing(task) => write!(
                f,
                "lint runs the mise task {task}, which neither [tasks] in mise.toml nor a mise task folder defines"
            ),
            Self::TaskFileSymlink { task, path } => write!(
                f,
                "lint runs the mise task {task}, which {path} provides as a symlink; mise would run a target this check cannot read, so make it a regular file"
            ),
            Self::TaskFileSubmodule { task, path } => write!(
                f,
                "lint runs the mise task {task}, which {path} provides from a submodule; a submodule's files are not part of the tracked tree, so move the file into this repository"
            ),
            Self::TaskFileNotExecutable { task, path } => write!(
                f,
                "lint runs the mise task {task}, but {path} is not executable in the git index, so mise skips it; run `git update-index --chmod=+x {path}`"
            ),
            Self::TaskToolUndeclared { task, tool } => write!(
                f,
                "the mise task {task} uses {tool}, which lint.tools does not name; the job installs only the tools it names, so the task would fall back to whatever the runner has"
            ),
            Self::TaskEdge { task, key } => write!(
                f,
                "lint runs the mise task {task}, which uses {key}; mise follows that name to a file or another task this check cannot read, so make the lint one self-contained task-folder file"
            ),
            Self::TaskFolderLink { task, path, kind } => write!(
                f,
                "lint runs the mise task {task}, but {path} is a {kind} on a mise task folder path; mise follows it to files this check cannot read, so replace it with regular files"
            ),
            Self::TaskNameColon { task, path } => write!(
                f,
                "lint runs the mise task {task}, but {path} has a colon in its name; mise reads a colon as a folder separator, so a symlinked folder could shadow it; rename the file"
            ),
            Self::TaskFileFiltered { task, path } => write!(
                f,
                "lint runs the mise task {task}, but git applies a filter attribute to {path}, so the checked-out file can differ from the tracked one; remove the filter for it"
            ),
            Self::TaskDefinedTwice { task, path } => write!(
                f,
                "lint runs the mise task {task}, which is defined twice: in a [tasks] table of the mise config and by {path}; define it once"
            ),
            Self::NodeRequired => f.write_str(
                "a workflow uses actions/github-script (the private-sources hand-off renders one), and jactionlint checks its script only with node on PATH; pin node in mise.toml and run `mise lock`",
            ),
        }
    }
}
