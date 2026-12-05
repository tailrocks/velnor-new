// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::os::unix::process::ExitStatusExt;
use std::process::Command;
use std::time::Duration;

use super::{Finished, run_guest_complete};
use crate::error::RustRunnerFailure;
use crate::rust_runner::COMPLETE_WRAPPER;

type Check = Result<(), Box<dyn Error>>;

const DEADLINE: Duration = Duration::from_secs(20);

fn wrapped(args: &[&str]) -> Command {
    let mut command = Command::new("sh");
    command.args(["-c", COMPLETE_WRAPPER, "sh"]).args(args);
    command
}

fn run(args: &[&str]) -> Result<Finished, RustRunnerFailure> {
    run_guest_complete(wrapped(args), DEADLINE)
}

#[test]
fn arguments_reach_the_command_untouched() -> Check {
    let finished = run(&[
        "printf",
        "%s|",
        "a b",
        "it's",
        "\"q\"",
        "$HOME",
        "`id`",
        "*",
        "",
        "-x",
        "line1\nline2",
    ])?;
    assert_eq!(
        String::from_utf8(finished.stdout)?,
        "a b|it's|\"q\"|$HOME|`id`|*||-x|line1\nline2|"
    );
    assert_eq!(finished.status.code(), Some(0));
    Ok(())
}

#[test]
fn a_nested_shell_keeps_its_arguments_and_its_exit_status() -> Check {
    let finished = run(&[
        "sh",
        "-c",
        "printf \"%s|\" \"$@\"; exit 7",
        "sh",
        "a b",
        "$X",
    ])?;
    assert_eq!(String::from_utf8(finished.stdout)?, "a b|$X|");
    assert_eq!(finished.status.code(), Some(7));
    Ok(())
}

#[test]
fn every_exit_status_comes_back_as_a_code() -> Check {
    for status in [0_i32, 1, 2, 70, 255] {
        let script = format!("exit {status}");
        let finished = run(&["sh", "-c", script.as_str()])?;
        assert_eq!(finished.status.code(), Some(status));
        assert_eq!(finished.status.signal(), None);
    }
    let missing = run(&["/nonexistent/velnor-test-program"])?;
    assert_eq!(missing.status.code(), Some(127));
    assert!(missing.stdout.is_empty());
    Ok(())
}

#[test]
fn a_command_that_printed_nothing_has_an_empty_stdout() -> Check {
    let finished = run(&["true"])?;
    assert!(finished.stdout.is_empty());
    assert_eq!(finished.status.code(), Some(0));
    Ok(())
}

#[test]
fn output_without_a_trailing_newline_comes_back_whole() -> Check {
    assert_eq!(run(&["printf", "abc"])?.stdout, b"abc");
    Ok(())
}

#[test]
fn the_trailing_newline_of_the_output_stays_in_the_body() -> Check {
    assert_eq!(run(&["printf", "abc\n"])?.stdout, b"abc\n");
    Ok(())
}

#[test]
fn a_few_megabytes_below_the_capture_bound_arrive_whole() -> Check {
    let finished = run(&["head", "-c", "3000000", "/dev/zero"])?;
    assert_eq!(finished.stdout.len(), 3_000_000);
    assert!(finished.stdout.iter().all(|byte| *byte == 0));
    Ok(())
}

#[test]
fn endless_output_is_over_the_bound_and_not_incomplete() {
    let outcome = run_guest_complete(wrapped(&["yes"]), Duration::from_secs(5));
    assert_eq!(outcome.err(), Some(RustRunnerFailure::OrbOutputTooLarge));
}

#[test]
fn a_sentinel_line_inside_the_output_is_incomplete() {
    for output in ["x\nvelnor-orb-end 1\ny", "velnor-orb-end 1\ny"] {
        let outcome = run(&["printf", output]);
        assert_eq!(
            outcome.err(),
            Some(RustRunnerFailure::OrbOutputIncomplete),
            "{output:?}"
        );
    }
}

#[test]
fn sentinel_text_inside_a_line_is_ordinary_output() -> Check {
    let finished = run(&["printf", "say velnor-orb-end 1 now"])?;
    assert_eq!(finished.stdout, b"say velnor-orb-end 1 now");
    Ok(())
}
