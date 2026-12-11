// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::RepoPath;

use crate::release_steps::shell_word;
use crate::rules::RenderedStep;

pub(crate) fn export(root: Option<&RepoPath>, output: &RepoPath) -> RenderedStep {
    let root = root.map_or(".", RepoPath::as_str);
    RenderedStep {
        name: "velnor-ci inputs reads export".to_owned(),
        run: Some(format!(
            "velnor-ci inputs reads export --root {} --out {}",
            shell_word(root),
            shell_word(output.as_str())
        )),
        ..RenderedStep::generated()
    }
}

pub(crate) fn audit(root: Option<&RepoPath>, file: &RepoPath) -> RenderedStep {
    let root = root.map_or(".", RepoPath::as_str);
    RenderedStep {
        name: format!("velnor-ci inputs audit --root {root}"),
        run: Some(format!(
            "velnor-ci inputs audit --root {} --lint-reads {}",
            shell_word(root),
            shell_word(file.as_str())
        )),
        ..RenderedStep::generated()
    }
}
