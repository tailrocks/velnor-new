// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::cell::RefCell;
use std::path::PathBuf;

thread_local! {
    static WORKFLOW: RefCell<String> = const { RefCell::new(String::new()) };
}

pub(crate) fn in_workflow<T>(id: &str, body: impl FnOnce() -> T) -> T {
    let before = WORKFLOW.replace(id.to_owned());
    let result = body();
    WORKFLOW.set(before);
    result
}

pub(crate) fn current_file() -> String {
    WORKFLOW.with_borrow(|id| id.rsplit('/').next().unwrap_or_default().to_owned())
}

pub(crate) fn current_directory() -> Option<PathBuf> {
    WORKFLOW.with_borrow(|id| crate::job_trust_boundary_view::workflow_location(id).map(|(directory, _)| directory))
}
