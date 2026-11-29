// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::future::{Future, poll_fn};
use std::pin::pin;
use std::task::Poll;

use anyhow::Result;

use super::*;
use crate::protocol::RunnerOs;

const EARLY_STEPS: usize = 3;
const ALL_STEPS: usize = 14;

fn dirs_in(root: &Path) -> WorkDirs {
    WorkDirs {
        root: root.to_path_buf(),
        logs: root.join("logs"),
        created_root: false,
        run: RunOptions {
            workspace: root.join("workspace"),
            temp: root.join("temp"),
            tool_cache: root.join("_tool"),
            runner_name: String::new(),
            os: RunnerOs::Linux,
        },
    }
}

async fn prepare_cancelled_after(
    dirs: &mut WorkDirs,
    polls: usize,
) -> Result<Option<LogFiles>, LifecycleError> {
    let shutdown = JobCancel::new();
    let mut prepare = pin!(dirs.prepare(&shutdown));
    let mut pending = 0;
    poll_fn(|context| match prepare.as_mut().poll(context) {
        Poll::Ready(result) => Poll::Ready(result),
        Poll::Pending => {
            pending += 1;
            if pending == polls {
                shutdown.cancel();
            }
            Poll::Pending
        }
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_shutdown_at_any_step_of_the_preparation_leaves_no_stale_temp_directory() -> Result<()> {
    let base = std::env::temp_dir().join(format!("velnor-workdir-{}", std::process::id()));
    for polls in 1..=ALL_STEPS {
        let root = base.join(polls.to_string());
        std::fs::create_dir_all(root.join("workspace/old"))?;
        std::fs::create_dir_all(root.join("temp"))?;
        std::fs::write(root.join("temp/stale"), b"stale")?;
        let mut dirs = dirs_in(&root);

        let prepared = prepare_cancelled_after(&mut dirs, polls).await;

        let stopped = matches!(prepared, Ok(None));
        assert!(
            stopped || polls > EARLY_STEPS,
            "a shutdown after step {polls} did not stop the preparation"
        );
        if stopped {
            dirs.remove_temp().await;
            assert!(!root.join("temp").exists(), "temp survived at step {polls}");
        }
        assert!(
            !root.join("temp/stale").exists(),
            "the stale file survived at step {polls}"
        );
    }
    std::fs::remove_dir_all(&base)?;
    Ok(())
}
