// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{LintCommand, RepoPath};

use super::lint_step;

fn scan(allow: &[&str]) -> Option<String> {
    let allow = allow
        .iter()
        .map(|path| RepoPath::new((*path).to_owned()))
        .collect::<Result<Vec<_>, _>>()
        .expect("every path is a repository path");
    lint_step(&LintCommand::SecretScan { allow }).run
}

#[test]
fn an_allow_path_with_a_shell_character_is_quoted_in_the_scan_command() {
    assert_eq!(
        scan(&["fixtures/a;b", "it's"]).as_deref(),
        Some("velnor-ci scan-secrets --allow 'fixtures/a;b' --allow 'it'\\''s'")
    );
}

#[test]
fn a_plain_allow_path_stays_unquoted_in_the_scan_command() {
    assert_eq!(
        scan(&["fixtures/keys", "docs"]).as_deref(),
        Some("velnor-ci scan-secrets --allow fixtures/keys --allow docs")
    );
}
