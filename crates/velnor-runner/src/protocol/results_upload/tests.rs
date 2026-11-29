// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt::Write as _;
use std::path::PathBuf;

use anyhow::Result;

use super::{BLOCK_SIZE, LogBlocks};

struct Log(PathBuf);

impl Log {
    fn write(name: &str, bytes: &[u8]) -> Result<Self> {
        let directory =
            std::env::temp_dir().join(format!("velnor-log-blocks-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&directory)?;
        let path = directory.join("job.log");
        std::fs::write(&path, bytes)?;
        Ok(Self(path))
    }
}

impl Drop for Log {
    fn drop(&mut self) {
        if let Some(directory) = self.0.parent() {
            let _removed = std::fs::remove_dir_all(directory);
        }
    }
}

async fn drain(log: &Log) -> Result<(Vec<Vec<u8>>, i64)> {
    let (mut blocks, _) = LogBlocks::open(&log.0).await?;
    let mut drained = Vec::new();
    while let Some((block, _)) = blocks.next().await? {
        assert!(block.len() <= BLOCK_SIZE, "{} bytes", block.len());
        assert_eq!(block.capacity(), BLOCK_SIZE);
        drained.push(block);
    }
    Ok((drained, blocks.lines))
}

#[tokio::test]
async fn log_block_never_outgrows_its_capacity() -> Result<()> {
    let mut text = String::new();
    let mut number = 0_u32;
    while text.len() < BLOCK_SIZE * 2 + 1000 {
        writeln!(text, "{number:020} {}", "x".repeat(40))?;
        number += 1;
    }
    let log = Log::write("capacity", text.as_bytes())?;

    let (blocks, lines) = drain(&log).await?;

    assert!(blocks.len() >= 3, "{} blocks", blocks.len());
    assert_eq!(blocks.concat(), text.as_bytes());
    assert_eq!(lines, i64::from(number));
    Ok(())
}

#[tokio::test]
async fn log_block_splits_a_line_longer_than_a_block_without_loss() -> Result<()> {
    let text = vec![b'y'; BLOCK_SIZE * 2 + 10];
    let log = Log::write("long-line", &text)?;

    let (blocks, lines) = drain(&log).await?;

    assert_eq!(blocks.len(), 3);
    assert_eq!(blocks.concat(), text);
    assert_eq!(lines, 1);
    Ok(())
}
