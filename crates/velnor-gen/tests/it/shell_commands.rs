// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_render::{ShellCommand, shell_commands, shell_spans};

fn command(env: &[(&str, &str)], argv: &[&str], exported: bool) -> ShellCommand {
    ShellCommand {
        env: env
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect(),
        argv: argv.iter().map(|word| (*word).to_owned()).collect(),
        exported,
    }
}

#[test]
fn escaped_newlines_join_words_and_preserve_commands() {
    for newline in ["\n", "\r\n"] {
        for (input, expected) in [
            (
                format!("echo x\\{newline}y"),
                command(&[], &["echo", "xy"], false),
            ),
            (
                format!("echo \"x\\{newline}y\""),
                command(&[], &["echo", "xy"], false),
            ),
            (
                format!("export A=1 \\{newline}B=2"),
                command(&[("A", "1"), ("B", "2")], &[], true),
            ),
            (
                format!("A=1 \\{newline}B=2 \\{newline}oxlint ."),
                command(&[("A", "1"), ("B", "2")], &["oxlint", "."], false),
            ),
        ] {
            assert_eq!(shell_commands(&input), vec![expected], "{input:?}");
        }
    }
}

#[test]
fn escaped_newlines_span_the_continued_word_verbatim() {
    let input = "echo x\\\nyy";
    assert_eq!(
        shell_spans(input),
        vec![vec![("echo".to_owned(), 0, 4), ("xyy".to_owned(), 5, 10)]]
    );
}

#[test]
fn comments_and_single_ampersands_split_commands() {
    assert_eq!(shell_commands("# gitleaks dir ."), Vec::<ShellCommand>::new());
    assert_eq!(
        shell_commands("echo x & gitleaks dir ."),
        vec![
            command(&[], &["echo", "x"], false),
            command(&[], &["gitleaks", "dir", "."], false),
        ]
    );
    assert_eq!(
        shell_commands("echo 'a & b'"),
        vec![command(&[], &["echo", "a & b"], false)]
    );
}

#[test]
fn comments_are_discarded_only_at_unquoted_word_boundaries() {
    assert_eq!(
        shell_commands("scan target . # --ignore-gitleaks-allow"),
        vec![command(&[], &["scan", "target", "."], false)]
    );
    assert_eq!(
        shell_commands("echo foo#bar 'baz # qux' \"a # b\""),
        vec![command(&[], &["echo", "foo#bar", "baz # qux", "a # b"], false)]
    );
    assert_eq!(
        shell_commands("# oxlint is installed separately\ntrue"),
        vec![command(&[], &["true"], false)]
    );
    assert_eq!(
        shell_commands("echo 'gitleaks git .' | # comment\ncat"),
        vec![
            command(&[], &["echo", "gitleaks git ."], false),
            command(&[], &["cat"], false),
        ]
    );
}

#[test]
fn env_split_string_expands_assignments_and_commands() {
    for (input, expected) in [
        (
            "env -S 'RUSTC_WRAPPER=sccache' cargo test",
            command(&[("RUSTC_WRAPPER", "sccache")], &["cargo", "test"], false),
        ),
        (
            "env -S'OXLINT_THREADS=64' bunx oxlint .",
            command(&[("OXLINT_THREADS", "64")], &["bunx", "oxlint", "."], false),
        ),
        (
            "env --split-string 'gitleaks dir .'",
            command(&[], &["gitleaks", "dir", "."], false),
        ),
    ] {
        assert_eq!(shell_commands(input), vec![expected], "{input:?}");
    }
}
