// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::io::{BufRead, BufReader, Read};
use std::process::Child;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};

use crate::exec_builder::HANG_GUARD;
use crate::exec_support::Ran;

const SLICE: Duration = Duration::from_millis(50);

pub(crate) struct Reading {
    child: Child,
    lines: Receiver<String>,
    captured: Arc<Mutex<String>>,
    stdout: Option<JoinHandle<String>>,
    stderr: Option<JoinHandle<String>>,
    started: Instant,
}

fn drain(
    stream: impl Read + Send + 'static,
    captured: &Arc<Mutex<String>>,
    lines: Option<mpsc::Sender<String>>,
) -> JoinHandle<String> {
    let captured = Arc::clone(captured);
    std::thread::spawn(move || {
        let mut all = String::new();
        for line in BufReader::new(stream).lines().map_while(Result::ok) {
            all.push_str(&line);
            all.push('\n');
            let mut shared = captured.lock().unwrap_or_else(PoisonError::into_inner);
            shared.push_str(&line);
            shared.push('\n');
            drop(shared);
            if let Some(sender) = &lines {
                let _ = sender.send(line);
            }
        }
        all
    })
}

impl Reading {
    pub(crate) fn of(mut child: Child) -> Result<Self> {
        let stdout = child.stdout.take().context("the runner stdout")?;
        let stderr = child.stderr.take().context("the runner stderr")?;
        let (sender, lines) = mpsc::channel();
        let captured = Arc::new(Mutex::new(String::new()));
        Ok(Self {
            stdout: Some(drain(stdout, &captured, Some(sender))),
            stderr: Some(drain(stderr, &captured, None)),
            child,
            lines,
            captured,
            started: Instant::now(),
        })
    }

    pub(crate) fn captured(&self) -> String {
        self.captured
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub(crate) fn running(&mut self) -> Result<bool> {
        Ok(self.child.try_wait().context("poll the runner")?.is_none())
    }

    pub(crate) fn wait_for_line(&mut self, needle: &str) -> Result<()> {
        loop {
            match self.lines.recv_timeout(SLICE) {
                Ok(line) if line.contains(needle) => return Ok(()),
                Ok(_) | Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    let status = self.child.try_wait().context("poll the runner")?;
                    bail!(
                        "stdout closed before it logged {needle} (status {status:?})\n{}",
                        self.captured()
                    );
                }
            }
            if let Some(status) = self.child.try_wait().context("poll the runner")? {
                while let Ok(line) = self.lines.try_recv() {
                    if line.contains(needle) {
                        return Ok(());
                    }
                }
                bail!(
                    "the job exited with {status} before it logged {needle}\n{}",
                    self.captured()
                );
            }
            if self.started.elapsed() > HANG_GUARD {
                bail!(
                    "no {needle} line within the hang guard\n{}",
                    self.captured()
                );
            }
        }
    }

    pub(crate) fn finish(mut self) -> Result<Ran> {
        let status = self.child.wait().context("wait for the runner")?;
        let text = |handle: Option<JoinHandle<String>>| {
            handle
                .ok_or_else(|| anyhow!("the output is joined once"))?
                .join()
                .map_err(|_| anyhow!("the output reader panicked"))
        };
        Ok(Ran {
            stdout: text(self.stdout.take())?,
            stderr: text(self.stderr.take())?,
            code: status.code(),
            elapsed: self.started.elapsed(),
        })
    }
}
