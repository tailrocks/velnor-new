// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::path::Path;

use velnor_gen::io::check_repository_policy;
use velnor_model::RepoView;

type TestResult = Result<(), Box<dyn Error>>;

#[test]
fn every_generated_sample_workflow_passes_repository_policy() -> TestResult {
    let root = crate::golden::samples();
    let mut checked = 0usize;
    for sample in crate::golden::sample_dirs(&root)? {
        let expected = sample.join("expected");
        let mut repo = RepoView::default();
        for (path, bytes) in crate::golden::files_under(&expected)? {
            if !path.as_str().starts_with(".github/workflows/") {
                continue;
            }
            repo.tracked_paths.insert(path.clone());
            repo.files.insert(path, bytes);
        }
        if repo.files.is_empty() {
            continue;
        }
        checked += 1;
        if let Err(error) = check_repository_policy(Path::new("."), &repo) {
            return Err(format!("{}: {error}", sample.display()).into());
        }
    }
    assert!(checked > 0, "no sample expected workflows were checked");
    Ok(())
}
