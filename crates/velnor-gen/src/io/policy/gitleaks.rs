// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

//! Shared gitleaks scan detection for workflow and hook policy checks.

/// True when a gitleaks command asks for a diff-only scan (`--diff`, `--staged`,
/// `--pre-commit`); `--diff-merges` is a git log option and does not count.
pub(super) fn diff_only_gitleaks(command: &str) -> bool {
    command.split_whitespace().any(|token| {
        let token = token.trim_matches(|c| c == '"' || c == '\'');
        token == "--diff"
            || token == "--staged"
            || token == "--pre-commit"
            || token.starts_with("--diff=")
    })
}

/// True when a command actually runs a gitleaks scan, not `gitleaks version`.
pub(super) fn gitleaks_scan(command: &str) -> bool {
    let mut tokens = command
        .split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '/' | '.' | '=')))
        .filter(|token| !token.is_empty());
    while let Some(token) = tokens.next() {
        if token == "gitleaks" || token.ends_with("/gitleaks") {
            return tokens.next().is_some_and(|next| {
                matches!(next, "git" | "dir" | "detect" | "protect" | "stdin")
            });
        }
    }
    false
}
