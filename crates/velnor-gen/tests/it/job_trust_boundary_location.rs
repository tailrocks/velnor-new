// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::cell::RefCell;
use std::path::PathBuf;

thread_local! {
    static WORKFLOW: RefCell<String> = const { RefCell::new(String::new()) };
}

/// Runs a scan of the workflow `id` (`sample/file.yml` or `repository/file.yml`). The scans take workflow text
/// only, so what a rule needs to know about the file travels here: its name (the release mint is bound to
/// `release.yml`) and its directory (a local reusable workflow is read from it). Text scanned outside this scope
/// has neither, and a rule bound to a file never holds for it.
pub(crate) fn in_workflow<T>(id: &str, body: impl FnOnce() -> T) -> T {
    let before = WORKFLOW.replace(id.to_owned());
    let result = body();
    WORKFLOW.set(before);
    result
}

pub(crate) fn current_file() -> String {
    WORKFLOW.with_borrow(|id| id.rsplit('/').next().unwrap_or_default().to_owned())
}

/// The directory of the workflow being scanned, where its local reusable workflows are.
pub(crate) fn current_directory() -> Option<PathBuf> {
    WORKFLOW.with_borrow(|id| crate::job_trust_boundary_view::workflow_location(id).map(|(directory, _)| directory))
}
