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
    HelperGatesBun {
        found: usize,
    },
    HelperGatesBunVersion(String),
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
        target: Option<String>,
    },
    TaskFolderLink {
        task: String,
        path: String,
        kind: &'static str,
    },
    TaskFileFiltered {
        task: String,
        path: String,
    },
    TaskDefinedTwice {
        task: String,
        path: String,
    },
    TaskExtends(String),
    TaskFileUnread(String),
    TaskFileHeader {
        task: String,
        path: String,
        key: &'static str,
    },
    TaskFolderToml {
        task: String,
        path: String,
    },
    TaskPattern {
        task: String,
        key: &'static str,
        target: String,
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
            Self::HelperGatesBun { found } => write!(
                f,
                "the Helper gates job installs one locked Bun version, but mise.toml and mise.lock resolve {found} for this runner; pin one Bun in mise.toml and run `mise lock`"
            ),
            Self::HelperGatesBunVersion(version) => write!(
                f,
                "the Helper gates job installs Bun from a release, but mise.lock resolves {version:?}; pin a numeric release such as 1.4.5 and run `mise lock`"
            ),
            Self::TaskMissing(task) => write!(
                f,
                "lint runs the mise task {task}, which neither [tasks] in mise.toml nor an executable file in a mise task folder defines"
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
                "lint runs the mise task {task}, but {path} is not executable in the git index, so mise refuses to run it; run `git update-index --chmod=+x {path}`"
            ),
            Self::TaskToolUndeclared { task, tool } => write!(
                f,
                "the mise task {task} uses {tool}, which lint.tools does not name; the job installs only the tools it names, so the task would fall back to whatever the runner has"
            ),
            Self::TaskEdge { task, key, target: None } => write!(
                f,
                "lint runs the mise task {task}, which uses {key}; mise runs a file this check cannot read, so put the commands in the task's own run, or make the task a task-folder file"
            ),
            Self::TaskEdge { task, key, target: Some(target) } => write!(
                f,
                "lint runs the mise task {task}, which reaches {target} through {key}, but no [tasks] entry of the mise config defines {target} alone (a task-folder file would run unchecked); define {target} in a [tasks] table so its tools are checked, or fold it into {task}"
            ),
            Self::TaskFolderLink { task, path, kind } => write!(
                f,
                "lint runs the mise task {task}, but {path} is a {kind} on a mise task folder path; mise follows it to files this check cannot read, and any named task could come from them, so replace it with regular files or name the task by its file path (./<path>)"
            ),
            Self::TaskFileFiltered { task, path } => write!(
                f,
                "lint runs the mise task {task}, but git applies a filter attribute to {path}, so the checked-out file can differ from the tracked one; remove the filter for it"
            ),
            Self::TaskDefinedTwice { task, path } => write!(
                f,
                "lint runs the mise task {task}, which is defined twice: in a [tasks] table of the mise config and by {path}; define it once"
            ),
            Self::TaskFileUnread(path) => write!(
                f,
                "lint runs the mise task file {path}, which is tracked and executable but whose git blob cannot be read, so its MISE header cannot be checked; fetch the missing objects"
            ),
            Self::TaskFileHeader { task, path, key } => write!(
                f,
                "lint runs the mise task {task}, but its file {path} sets {key} in a MISE header comment; mise applies it and this check does not follow it, so move it into [tasks] of mise.toml"
            ),
            Self::TaskExtends(task) => write!(
                f,
                "lint runs the mise task {task}, or a task it reaches, which uses extends; mise merges a template this check does not read, so inline the template into the task"
            ),
            Self::TaskFolderToml { task, path } => write!(
                f,
                "lint runs the mise task {task}, but {path} is a TOML file in a mise task folder, which mise loads as task definitions this check cannot read; move its tasks into [tasks] of mise.toml, or name the task by its file path (./<path>)"
            ),
            Self::TaskPattern { task, key, target } => write!(
                f,
                "lint runs the mise task {task}, which reaches {target} through {key}; mise expands a pattern or a tag to tasks this check cannot list, so name the tasks explicitly"
            ),
            Self::NodeRequired => f.write_str(
                "a workflow uses actions/github-script (the private-sources hand-off renders one), and jactionlint checks its script only with node on PATH; pin node in mise.toml and run `mise lock`",
            ),
        }
    }
}
