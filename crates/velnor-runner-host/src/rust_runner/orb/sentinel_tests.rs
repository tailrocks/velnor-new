// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::split_sentinel;
use crate::error::RustRunnerFailure;

const INCOMPLETE: Result<(usize, u8), RustRunnerFailure> =
    Err(RustRunnerFailure::OrbOutputIncomplete);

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

#[test]
fn an_output_without_the_sentinel_is_incomplete() {
    for output in [&b""[..], b"1 /sbin/init\n", b"no tail", b"\n"] {
        assert_eq!(split_sentinel(output), INCOMPLETE, "{output:?}");
    }
}

#[test]
fn a_sentinel_without_its_leading_newline_is_incomplete() {
    assert_eq!(split_sentinel(b"velnor-orb-end 0\n"), INCOMPLETE);
}

#[test]
fn a_sentinel_without_its_final_newline_is_incomplete() {
    assert_eq!(split_sentinel(b"x\nvelnor-orb-end 0"), INCOMPLETE);
}

#[test]
fn a_status_that_is_not_a_plain_decimal_up_to_255_is_incomplete() {
    for status in [
        "256", "-1", "+1", " 1", "1 ", "", "0x", "0x1", "007", "00", "1\r", "a",
    ] {
        let output = format!("x\nvelnor-orb-end {status}\n");
        assert_eq!(split_sentinel(output.as_bytes()), INCOMPLETE, "{status:?}");
    }
}

#[test]
fn bytes_after_the_tail_are_incomplete() {
    assert_eq!(split_sentinel(b"x\nvelnor-orb-end 0\nmore"), INCOMPLETE);
    assert_eq!(split_sentinel(b"x\nvelnor-orb-end 0\n\n"), INCOMPLETE);
}

#[test]
fn a_sentinel_line_repeated_in_the_middle_is_incomplete() {
    assert_eq!(
        split_sentinel(b"x\nvelnor-orb-end 0\ny\nvelnor-orb-end 0\n"),
        INCOMPLETE
    );
}

#[test]
fn a_sentinel_at_the_start_of_the_body_is_incomplete() {
    assert_eq!(
        split_sentinel(b"velnor-orb-end 0\nx\nvelnor-orb-end 0\n"),
        INCOMPLETE
    );
}

#[test]
fn every_proper_prefix_of_the_tail_is_incomplete() {
    let tail = b"\nvelnor-orb-end 25\n";
    for cut in 0..tail.len() {
        let mut output = b"data".to_vec();
        output.extend_from_slice(&tail[..cut]);
        assert_eq!(split_sentinel(&output), INCOMPLETE, "cut at {cut}");
    }
    let mut whole = b"data".to_vec();
    whole.extend_from_slice(tail);
    assert_eq!(body(&whole), Ok((&b"data"[..], 25)));
}
