// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::fs;

use crate::facts::TestResult;
use crate::job_trust_boundary_exception_shape::{actual_shape, shape_path};
use crate::job_trust_boundary_exceptions::entries;

/// Rewrites `tests/data/job-trust/shapes/*.json` from the committed workflows: one file per exception, the whole
/// job as the shape. Run it only to accept a reviewed change to an excepted job: `mise run job-shapes`. Ignored
/// by default so that the suite never rewrites what it checks.
#[test]
#[ignore = "rewrites the reviewed shapes; run with `mise run job-shapes`"]
fn write_the_job_shapes() -> TestResult {
    let mut written: BTreeMap<std::path::PathBuf, String> = BTreeMap::new();
    for entry in entries() {
        let (dir, file) = crate::job_trust_boundary_view::workflow_location(entry.workflow).ok_or("workflow")?;
        let workflow = crate::yaml_tree::document(&fs::read_to_string(dir.join(file))?)?;
        let text = format!("{}\n", serde_json::to_string_pretty(&actual_shape(&workflow, entry))?);
        let path = shape_path(entry);
        if let Some(earlier) = written.get(&path) {
            assert_eq!(earlier, &text, "{} shares {} with another copy of the job, and the copies differ", entry.workflow, entry.shape);
        }
        written.insert(path, text);
    }
    let directory = shape_path(entries().next().ok_or("entries")?).parent().ok_or("directory")?.to_path_buf();
    for item in fs::read_dir(&directory)? {
        let path = item?.path();
        if !written.contains_key(&path) {
            fs::remove_file(path)?;
        }
    }
    for (path, text) in written {
        fs::write(path, text)?;
    }
    Ok(())
}
