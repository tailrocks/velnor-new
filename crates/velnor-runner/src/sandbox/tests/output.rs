// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::io::{Cursor, Error, Write};

use super::super::output::drain;

struct Refusing;

impl Write for Refusing {
    fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
        Err(Error::other("full"))
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn only_the_cap_is_kept_and_the_rest_is_still_read_to_the_end() {
    let mut source = Cursor::new(vec![7_u8; 3_000_000]);
    let mut sink = Vec::new();

    let kept = drain(&mut source, &mut sink, 1000);

    assert_eq!(kept, 1000);
    assert_eq!(sink, vec![7_u8; 1000]);
    assert_eq!(source.position(), 3_000_000);
}

#[test]
fn a_sink_that_fails_never_stops_the_job_from_writing() {
    let mut source = Cursor::new(vec![1_u8; 500_000]);

    drain(&mut source, Refusing, 1 << 20);

    assert_eq!(source.position(), 500_000);
}
