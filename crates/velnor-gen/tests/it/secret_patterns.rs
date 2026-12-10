// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use crate::facts::path;
use crate::pipeline::{pin_helper, view, workflow};

const FIRST: &str = "0.1.129";
const BELOW: &str = "0.1.128";

fn render(config: &str, version: &str) -> Result<String, Box<dyn Error>> {
    let mut repo = view(&["Cargo.toml"], None)?;
    pin_helper(&mut repo, version)?;
    repo.files
        .insert(path(".velnor/rust-ci.toml")?, config.as_bytes().to_vec());
    Ok(match workflow(&repo) {
        Ok(text) => text,
        Err(error) => format!("refused: {error:?}"),
    })
}

fn lint(extra: &str) -> String {
    format!("[[lint]]\nkind = 'secret-patterns'\n{extra}")
}

#[test]
fn the_secret_patterns_lint_is_refused_below_the_helper_that_ships_scan_secrets()
-> Result<(), Box<dyn Error>> {
    let refused = render(&lint(""), BELOW)?;
    assert!(refused.contains("ConfigKeyHelperTooOld"), "{refused}");
    assert!(refused.contains("secret-patterns"), "{refused}");
    let allow = render(&lint("allow = ['fixtures']\n"), BELOW)?;
    assert!(allow.contains("ConfigKeyHelperTooOld"), "{allow}");
    let accepted = render(&lint(""), FIRST)?;
    assert!(!accepted.contains("refused"), "{accepted}");
    assert!(accepted.contains("lint-secret-patterns:"), "{accepted}");
    Ok(())
}

#[test]
fn allow_paths_render_sorted_and_without_a_trailing_slash_in_one_command()
-> Result<(), Box<dyn Error>> {
    let text = render(&lint("allow = ['fixtures/b/', 'fixtures/a', 'x.txt']\n"), FIRST)?;
    assert!(
        text.contains("scan-secrets --allow fixtures/a --allow fixtures/b --allow x.txt'"),
        "{text}"
    );
    assert!(render(&lint(""), FIRST)?.contains("scan-secrets'"));
    Ok(())
}

#[test]
fn an_allow_entry_that_is_not_a_plain_repository_path_is_refused() -> Result<(), Box<dyn Error>> {
    for entry in [
        "'fixtures/*'",
        "'fixtures/**'",
        "'a?b'",
        "'a[1]'",
        "'../x'",
        "'a/../b'",
        "'/abs'",
        "'a//b'",
        "'.'",
        "''",
        "'a b'",
    ] {
        let refused = render(&lint(&format!("allow = [{entry}]\n")), FIRST)?;
        assert!(refused.contains("refused") && refused.contains("lint.allow"), "{entry}: {refused}");
    }
    let duplicate = render(&lint("allow = ['a', 'a/']\n"), FIRST)?;
    assert!(duplicate.contains("lint.allow"), "{duplicate}");
    Ok(())
}

#[test]
fn allow_is_refused_on_every_other_lint_kind() -> Result<(), Box<dyn Error>> {
    for (kind, name) in [
        ("kind = 'jactionlint'", "jactionlint"),
        ("kind = 'alint'\nconfig = '.alint.yml'", "alint"),
        ("kind = 'mise-task'\ntask = 'check'", "mise-task"),
        ("kind = 'generated-check'", "generated-check"),
    ] {
        let refused = render(&format!("[[lint]]\n{kind}\nallow = ['fixtures']\n"), FIRST)?;
        assert!(refused.contains("LintKeyForeign"), "{name}: {refused}");
        assert!(refused.contains(name) && refused.contains("allow"), "{name}: {refused}");
    }
    Ok(())
}

#[test]
fn the_secret_patterns_lint_takes_none_of_the_keys_of_other_kinds() -> Result<(), Box<dyn Error>> {
    for (key, line) in [
        ("inputs", "inputs = ['src']"),
        ("gate_on_plan", "gate_on_plan = true"),
        ("from_source", "from_source = true"),
        ("task", "task = 'check'"),
        ("tools", "tools = ['jactionlint']"),
        ("config", "config = '.alint.yml'"),
        ("probe", "probe = 'scripts/probe.sh'"),
    ] {
        let refused = render(&lint(&format!("{line}\n")), FIRST)?;
        assert!(refused.contains("LintKeyForeign"), "{key}: {refused}");
        assert!(refused.contains(key), "{key}: {refused}");
    }
    Ok(())
}

#[test]
fn an_allow_path_with_a_shell_character_is_quoted_in_the_command() -> Result<(), Box<dyn Error>> {
    let text = render(&lint("allow = ['fixtures/a;b']\n"), FIRST)?;
    assert!(
        text.contains("scan-secrets --allow 'fixtures/a;b'"),
        "{text}"
    );
    Ok(())
}
