// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::split_sentinel;
use crate::error::RustRunnerFailure;

fn body(output: &[u8]) -> Result<(&[u8], u8), RustRunnerFailure> {
    split_sentinel(output).map(|(at, status)| (&output[..at], status))
}

#[test]
fn a_command_that_printed_nothing_has_an_empty_body() {
    assert_eq!(body(b"\nvelnor-orb-end 0\n"), Ok((&b""[..], 0)));
}

#[test]
fn the_body_is_everything_before_the_tail() {
    assert_eq!(body(b"a\nb\nvelnor-orb-end 3\n"), Ok((&b"a\nb"[..], 3)));
}

#[test]
fn the_commands_own_trailing_newline_survives() {
    assert_eq!(body(b"a\n\nvelnor-orb-end 0\n"), Ok((&b"a\n"[..], 0)));
}

#[test]
fn statuses_up_to_255_are_read() {
    for status in [1_u8, 2, 70, 127, 255] {
        let output = format!("x\nvelnor-orb-end {status}\n");
        assert_eq!(body(output.as_bytes()), Ok((&b"x"[..], status)));
    }
}

#[test]
fn bytes_that_are_not_utf8_are_kept_whole() {
    let mut output = vec![0xff, 0xfe, b'\n', 0x00, 0x80];
    output.extend_from_slice(b"\nvelnor-orb-end 0\n");
    assert_eq!(body(&output), Ok((&[0xff, 0xfe, b'\n', 0x00, 0x80][..], 0)));
}

#[test]
fn sentinel_text_inside_a_line_is_ordinary_output() {
    assert_eq!(
        body(b"foo velnor-orb-end 7\nvelnor-orb-end 1\n"),
        Ok((&b"foo velnor-orb-end 7"[..], 1))
    );
}
