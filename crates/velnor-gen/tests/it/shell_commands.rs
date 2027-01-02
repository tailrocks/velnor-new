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
