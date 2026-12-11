// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_gen::GenerateError;
use velnor_model::RepoView;
use velnor_rust::{DetectError, LintFault, Reason};

use crate::facts::{TestResult, path};
use crate::lint_lane::{MISE, repo};
use crate::pipeline::workflow;

pub(crate) fn with_mise(config: &str, extra: &str) -> Result<RepoView, Box<dyn std::error::Error>> {
    let mut view = repo(config)?;
    view.files
        .insert(path("mise.toml")?, format!("{MISE}{extra}").into_bytes());
    Ok(view)
}

pub(crate) fn refusal(view: &RepoView) -> Result<GenerateError, Box<dyn std::error::Error>> {
    let error = workflow(view).err().ok_or("accepted")?;
    Ok(*error
        .downcast::<GenerateError>()
        .map_err(|other| other.to_string())?)
}

pub(crate) fn fault_is(view: &RepoView, expected: impl Fn(&LintFault) -> bool) -> TestResult {
    match refusal(view)? {
        GenerateError::Detect(DetectError::Invalid {
            reason: Reason::Lint(found),
            ..
        }) => {
            assert!(expected(&found), "{found:?}");
            Ok(())
        }
        other => Err(format!("not a lint fault: {other:?}").into()),
    }
}

pub(crate) fn task_view(
    task: &str,
    files: &[(&str, bool)],
) -> Result<RepoView, Box<dyn std::error::Error>> {
    let config = format!("[[lint]]\nkind = 'mise-task'\ntask = '{task}'\n");
    let mut view = with_mise(&config, "")?;
    for (file, executable) in files {
        view.tracked_paths.insert(path(file)?);
        if *executable {
            view.executables.insert(path(file)?);
        }
    }
    Ok(view)
}

pub(crate) const LINT_EDGE: &str = "[[lint]]\nkind = 'mise-task'\ntask = 'edge'\n";

pub(crate) fn edge_view(definition: &str) -> Result<RepoView, Box<dyn std::error::Error>> {
    with_mise(LINT_EDGE, &format!("\n[tasks.edge]\n{definition}"))
}

pub(crate) fn with_gen(definition: &str) -> Result<RepoView, Box<dyn std::error::Error>> {
    with_mise(
        LINT_EDGE,
        &format!("\n[tasks.edge]\n{definition}\n[tasks.gen]\nrun = \"true\"\n"),
    )
}

pub(crate) fn executable(view: &mut RepoView, file: &str) -> TestResult {
    view.tracked_paths.insert(path(file)?);
    view.executables.insert(path(file)?);
    Ok(())
}
