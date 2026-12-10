// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::base_save::pinned;
use crate::facts::TestResult;
use velnor_gen::expected_files;

const PERMISSIONS: &str =
    "    permissions:\n      actions: write\n      contents: read\n      pull-requests: read\n";

fn cleanup(version: &str) -> Result<String, Box<dyn std::error::Error>> {
    expected_files(&pinned(version, "")?)?
        .remove(&velnor_render::DELTA_CLEANUP_PATH)
        .ok_or_else(|| "no cleanup workflow".into())
}

#[test]
fn a_helper_with_the_sweep_gets_an_hourly_cleanup_with_the_same_permissions() -> TestResult {
    let sweep = cleanup("0.1.129")?;
    let before = cleanup("0.1.128")?;
    assert!(sweep.contains("\npermissions: {}\n"), "{sweep}");
    assert!(sweep.contains(PERMISSIONS), "{sweep}");
    assert!(before.contains(PERMISSIONS), "{before}");
    assert!(!sweep.contains("workflow_run"), "{sweep}");
    assert!(sweep.contains("  schedule:\n    - cron: "), "{sweep}");
    assert!(sweep.contains("  workflow_dispatch: {}\n"), "{sweep}");
    assert!(
        sweep.contains("velnor-ci cache trim-deltas --sweep"),
        "{sweep}"
    );
    assert!(before.contains("  workflow_run:\n"), "{before}");
    assert!(!before.contains("--sweep"), "{before}");
    Ok(())
}
