// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::fs;
use std::path::Path;

use velnor_model::LintSyntax;
use velnor_render::{ACTIONS_CACHE, render_workflow};

use crate::cache_mode_scan::{carries_cache_mode, rendered_samples, without_github_mode};
use crate::fixed_uses::{at, step, workflow};
use crate::release_fixture::app;
use crate::rules::plan;

type TestResult = Result<(), Box<dyn Error>>;

#[test]
fn no_rendered_workflow_writes_cache_mode_but_as_a_job_level_literal() -> TestResult {
    let (release, _) = app()?;
    assert!(!without_github_mode(&release).contains("cache-mode"));
    let rust_ci = render_workflow(
        &plan(Vec::new())?,
        &workflow(step(&at(&ACTIONS_CACHE, ACTIONS_CACHE.commit), Vec::new())),
        LintSyntax::Jactionlint,
    )
    .map_err(|found| format!("{found:?}"))?;
    for text in rust_ci.values() {
        assert!(!without_github_mode(text).contains("cache-mode"));
    }
    let samples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../generator/samples");
    let files = rendered_samples(&samples)?;
    assert_ne!(files.len(), 0);
    for file in files {
        assert!(
            !carries_cache_mode(&fs::read_to_string(&file)?),
            "{}",
            file.display()
        );
    }
    Ok(())
}

#[test]
fn the_cache_mode_check_still_refuses_a_top_level_key_in_a_render() {
    let rendered = "permissions:\n  contents: read\ncache-mode: read\njobs:\n  build:\n    cache-mode: write\n";
    assert!(carries_cache_mode(rendered));
    assert!(!carries_cache_mode(
        "jobs:\n  build:\n    cache-mode: write\n"
    ));
}
