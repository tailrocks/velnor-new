// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::future::{Future, poll_fn};
use std::pin::pin;

use anyhow::Result;

use super::*;
use crate::protocol::RunnerOs;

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

fn temp_is_fresh(root: &Path) -> bool {
    root.join("temp").exists() && !root.join("temp/stale").exists()
}

async fn prepare_cancelled_once_temp_is_fresh(
    dirs: &mut WorkDirs,
    root: &Path,
) -> Result<Option<LogFiles>, LifecycleError> {
    let shutdown = JobCancel::new();
    let mut prepare = pin!(dirs.prepare(&shutdown));
    poll_fn(|context| {
        let polled = prepare.as_mut().poll(context);
        if polled.is_pending() && temp_is_fresh(root) {
            shutdown.cancel();
        }
        polled
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_shutdown_while_the_temp_directory_is_prepared_stops_before_the_next_directory()
-> Result<()> {
    let root = std::env::temp_dir().join(format!("velnor-workdir-{}", std::process::id()));
    std::fs::create_dir_all(root.join("workspace/old"))?;
    std::fs::create_dir_all(root.join("temp"))?;
    std::fs::write(root.join("temp/stale"), b"stale")?;
    let mut dirs = dirs_in(&root);

    let prepared = prepare_cancelled_once_temp_is_fresh(&mut dirs, &root).await;
    let stopped = matches!(prepared, Ok(None));
    let logs_created = root.join("logs").exists();
    dirs.remove_temp().await;
    let temp_left = root.join("temp").exists();
    std::fs::remove_dir_all(&root)?;

    assert!(stopped, "the preparation went on after the shutdown");
    assert!(
        !logs_created,
        "the logs directory was created after the shutdown"
    );
    assert!(!temp_left, "the temp directory survived the shutdown");
    Ok(())
}
