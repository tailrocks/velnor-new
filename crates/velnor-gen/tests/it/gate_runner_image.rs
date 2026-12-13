// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_gen::expected_files;
use velnor_model::RepoPath;

use crate::facts::TestResult;
use crate::gate_runner::{GATE_SET, declared, repinned};
use crate::golden::{load, samples};
use crate::yaml_tree::document;

#[test]
fn no_image_job_takes_the_gate_runner() -> TestResult {
    let view = repinned(
        load(&samples().join("image-plain"))?,
        Some(declared(GATE_SET)),
    )?;
    let generated = expected_files(&view).map_err(|error| error.to_string())?;
    let text = generated
        .get(&RepoPath::new(".github/workflows/image.yml")?)
        .ok_or("no image.yml")?;
    let parsed = document(text)?;
    let jobs = parsed["jobs"].as_object().ok_or("no jobs")?;
    assert!(!jobs.is_empty());
    for (id, job) in jobs {
        let on = job["runs-on"].as_str().unwrap_or_default();
        assert!(!on.contains(GATE_SET), "{id}: {on}");
    }
    Ok(())
}
