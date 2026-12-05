// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs::{File, TryLockError};
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::Result;

use crate::exec_support::Scratch;
use crate::native_checkout::{Rig, finish};

const HOLD_STEP: &str = r#"}
  ,
    {
      "Type": "action",
      "Id": "00000000-0000-0000-0000-000000000009",
      "Name": "__run",
      "ContextName": "__run",
      "Reference": { "Type": "script" },
      "DisplayNameToken": { "type": 0, "lit": "Hold" },
      "Inputs": {
        "type": 2,
        "map": [
          {
            "key": { "type": 0, "lit": "script" },
            "value": { "type": 0, "lit": "touch ../at-step; while [ ! -e ../release ]; do sleep 0.05; done" }
          }
        ]
      }
    }
  ],
  "Variables""#;

fn wait_for(path: &Path) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(120);
    while !path.exists() {
        anyhow::ensure!(
            Instant::now() < deadline,
            "{} never appeared",
            path.display()
        );
        std::thread::sleep(Duration::from_millis(25));
    }
    Ok(())
}

fn exclusively_lockable(lease: &Path) -> Result<bool> {
    let file = File::options().create(true).append(true).open(lease)?;
    match file.try_lock() {
        Ok(()) => Ok(true),
        Err(TryLockError::WouldBlock) => Ok(false),
        Err(TryLockError::Error(error)) => Err(error.into()),
    }
}

#[test]
fn a_checkout_holds_the_mirror_lease_for_the_whole_job() -> Result<()> {
    let rig = Rig::new()?;
    let job = rig.job_edit(
        "checkout_depth1",
        &rig.head,
        &rig.server_url(),
        &[("}\n  ],\n  \"Variables\"", HOLD_STEP)],
    )?;
    let scratch = Scratch::new()?;
    let runner = rig.start(&job, &scratch)?;
    let marker = scratch.workspace().with_file_name("at-step");
    let mut lease = rig.mirror().into_os_string();
    lease.push(".lease");
    let lease = std::path::PathBuf::from(lease);
    wait_for(&marker)?;
    let free_during = exclusively_lockable(&lease)?;
    std::fs::write(scratch.workspace().with_file_name("release"), "")?;
    let ran = finish(runner)?;
    assert_eq!(ran.code, Some(0), "{}\n{}", ran.stdout, ran.stderr);
    assert!(!free_during, "the lease was free while the job ran");
    assert!(exclusively_lockable(&lease)?, "the lease outlived the job");
    Ok(())
}
