// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_release::ReleaseError;

use crate::fixture::{PLZ, TestResult, edit, files, refusal};

const TEMPLATE_CALL: &str = "{{ get_env(name=\\\"GIT_TOKEN\\\") }}";
const ESCAPED_CALL: &str = "{{ \\u0067et_env(name=\\\"GIT_TOKEN\\\") }}";

fn refused_key(text: &str) -> Option<String> {
    let mut files = files();
    files
        .release_plz_toml
        .insert(".".to_owned(), text.to_owned());
    match refusal(&files) {
        Some(ReleaseError::UnlistedConfigKey { key, .. }) => Some(key),
        _ => None,
    }
}

#[test]
fn release_plz_changelog_templates_that_call_get_env_are_refused_in_every_spelling() {
    let escaped_key = "[changelog]\n\"b\\u006fdy\" = \"x\"\n";
    let inline = "changelog = { body = \"x\" }\n";
    let cases = [
        (
            format!("{PLZ}\n[changelog]\nbody = \"{TEMPLATE_CALL}\"\n"),
            "changelog.body",
        ),
        (
            format!("{PLZ}\n[changelog]\nbody = \"{ESCAPED_CALL}\"\n"),
            "changelog.body",
        ),
        (
            format!("{PLZ}\n[changelog]\nheader = \"{TEMPLATE_CALL}\"\n"),
            "changelog.header",
        ),
        (format!("{PLZ}\n{escaped_key}"), "changelog.body"),
        (format!("{inline}{PLZ}"), "changelog.body"),
    ];
    for (text, key) in cases {
        assert_eq!(refused_key(&text).as_deref(), Some(key), "{text}");
    }
}

#[test]
fn release_plz_keys_off_the_allowlist_are_refused_at_every_level() -> TestResult {
    let workspace = |line: &str| edit(PLZ, "[workspace]\n", &format!("[workspace]\n{line}\n"));
    let package = |line: &str| format!("{PLZ}\n[[package]]\nname = \"lib\"\n{line}\n");
    let cases = [
        (workspace("pr_body = \"x\"")?, "workspace.pr_body"),
        (workspace("pr_name = \"x\"")?, "workspace.pr_name"),
        (
            workspace("git_release_body = \"x\"")?,
            "workspace.git_release_body",
        ),
        (
            workspace("repo_url = \"https://example.invalid/x\"")?,
            "workspace.repo_url",
        ),
        (
            workspace("changelog_path = \"x\"")?,
            "workspace.changelog_path",
        ),
        (workspace("\"pr_b\\u006fdy\" = \"x\"")?, "workspace.pr_body"),
        (
            package("git_release_name = \"x\""),
            "package[1].git_release_name",
        ),
        (
            package("pr_branch_prefix = \"x-\""),
            "package[1].pr_branch_prefix",
        ),
        (
            format!("{PLZ}\n[[package]]\nname = \"lib\"\nunlisted = true\n"),
            "package[1].unlisted",
        ),
        (format!("{PLZ}\n[git]\nx = 1\n"), "git"),
    ];
    for (text, key) in cases {
        assert_eq!(refused_key(&text).as_deref(), Some(key), "{text}");
    }
    Ok(())
}

#[test]
fn release_plz_keys_on_the_allowlist_are_accepted() -> TestResult {
    let shared = "git_release_type = \"pre\"\nchangelog_update = false\ngit_tag_enable = true\ngit_release_enable = true\nrelease = true\n";
    let changelog = "[changelog]\ntrim = true\nsort_commits = \"newest\"\nprotect_breaking_commits = true\ntag_pattern = \"v.*\"\ncommit_parsers = [{ message = \"^feat\", group = \"Added\" }]\nlink_parsers = [{ pattern = \"#(\\\\d+)\", href = \"https://example.invalid/$1\" }]\n";
    let text = edit(PLZ, "[workspace]\n", &format!("[workspace]\n{shared}"))?;
    let text = format!("{text}\n[[package]]\nname = \"lib\"\n{shared}\n{changelog}");
    let mut files = files();
    files.release_plz_toml.insert(".".to_owned(), text);
    assert_eq!(refusal(&files), None);
    Ok(())
}

#[test]
fn release_plz_unknown_key_in_array_table_entry_is_refused_with_full_path() {
    let text = format!(
        "{PLZ}\n[changelog]\ncommit_parsers = [{{ message = \"feat\", group = \"Added\", foo = true }}]\n"
    );
    assert_eq!(
        refused_key(&text).as_deref(),
        Some("changelog.commit_parsers[0].foo")
    );
}

#[test]
fn release_plz_unknown_key_in_inline_table_is_refused_with_full_path() {
    let text = format!(
        "{PLZ}\n[changelog]\nlink_parsers = [{{ pattern = \"#(\\\\d+)\", href = \"https://example.invalid/$1\", extra = true }}]\n"
    );
    assert_eq!(
        refused_key(&text).as_deref(),
        Some("changelog.link_parsers[0].extra")
    );
}

#[test]
fn release_plz_allowed_nested_key_is_accepted() {
    let text = format!(
        "{PLZ}\n[changelog]\ncommit_parsers = [{{ message = \"feat\", group = \"Added\" }}]\n"
    );
    let mut files = files();
    files.release_plz_toml.insert(".".to_owned(), text);
    assert_eq!(refusal(&files), None);
}
