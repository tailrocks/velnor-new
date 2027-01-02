// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::os::unix::fs::symlink;

use velnor_cow::{CowEngine, CowPolicy, ReceiptV3};

use crate::support::{TestResult, assert_trees_equal, write};

#[test]
fn worker_counts_produce_identical_trees_reports_and_receipts() -> TestResult {
    let dir = tempfile::tempdir()?;
    let base = dir.path();
    let src = base.join("src");
    for directory in 0..8 {
        for file in 0..5 {
            let body = format!("dir-{directory}-file-{file}");
            write(&src, &format!("d{directory}/f{file}.txt"), body.as_bytes())?;
        }
    }
    symlink("d0/f0.txt", src.join("link"))?;
    let baseline = ReceiptV3::of_tree(&src)?;
    let baseline_bytes = baseline.encode();
    let mut reports = Vec::new();
    for jobs in [0usize, 1, 2, 8] {
        let dst = base.join(format!("dst-{jobs}"));
        let report = CowEngine::clone_tree(&src, &dst, CowPolicy::Fallback, jobs)?;
        let receipt = ReceiptV3::of_tree(&dst)?;
        assert_eq!(receipt, baseline, "jobs={jobs}");
        assert_eq!(receipt.encode(), baseline_bytes, "jobs={jobs}");
        assert_trees_equal(&src, &dst)?;
        assert_eq!(report.files_cloned + report.files_copied, 40, "jobs={jobs}");
        assert_eq!(report.dirs, 8, "jobs={jobs}");
        assert_eq!(report.symlinks, 1, "jobs={jobs}");
        assert_eq!(report.sockets_skipped, 0, "jobs={jobs}");
        reports.push(report);
    }
    for report in &reports[1..] {
        assert_eq!(report, &reports[0]);
    }
    assert!(fs::symlink_metadata(base.join("dst-8/d7/f4.txt")).is_ok());
    Ok(())
}
