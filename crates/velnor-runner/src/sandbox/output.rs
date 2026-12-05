// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs::File;
use std::io::{ErrorKind, PipeWriter, Read, Write};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use anyhow::{Context, Result};

use super::layout::run_dir_of;
use super::run_dir::OUTPUT_FILE;

pub(super) const KEPT_BYTES: usize = 1 << 20;
const HEAD_BYTES: u64 = 4096;
const CHUNK: usize = 64 * 1024;
const SETTLE: Duration = Duration::from_secs(5);

pub(super) fn drain(mut source: impl Read, mut sink: impl Write, cap: usize) -> usize {
    let mut kept = 0;
    let mut writable = true;
    let mut chunk = vec![0_u8; CHUNK];
    loop {
        match source.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => {
                let take = read.min(cap - kept);
                if writable && take > 0 {
                    writable = sink.write_all(&chunk[..take]).is_ok() && sink.flush().is_ok();
                    kept += take;
                }
            }
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(_) => break,
        }
    }
    kept
}

pub(super) struct Drained(Receiver<()>);

impl Drained {
    pub(super) fn wait(&self) {
        let _ = self.0.recv_timeout(SETTLE);
    }
}

pub(super) fn capture(
    sink: impl Write + Send + 'static,
    cap: usize,
) -> Result<(PipeWriter, PipeWriter, Drained)> {
    let (reader, writer) = std::io::pipe().context("create the output pipe")?;
    let second = writer.try_clone().context("share the output pipe")?;
    let (done, drained) = channel();
    std::thread::Builder::new()
        .name("job-output".to_owned())
        .spawn(move || {
            drain(reader, sink, cap);
            let _ = done.send(());
        })
        .context("drain the output pipe")?;
    Ok((writer, second, Drained(drained)))
}

pub(super) fn head(reservation: u64) -> String {
    let mut bytes = Vec::new();
    if let Ok(file) = File::open(run_dir_of(reservation).join(OUTPUT_FILE)) {
        let _ = file.take(HEAD_BYTES).read_to_end(&mut bytes);
    }
    String::from_utf8_lossy(&bytes).into_owned()
}
