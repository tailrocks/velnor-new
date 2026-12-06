// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::error::Error;

use velnor_ci::tools_local::HOME_PATHS;
use velnor_gen::expected_files;
use velnor_model::RepoPath;

use crate::lane_guard_generated::view;

const FIRST_HELPER_WITH_THE_PROXIES: &str = "0.1.125";

fn tools_cache_paths(workflow: &str) -> Vec<BTreeSet<String>> {
    let lines: Vec<&str> = workflow.lines().collect();
    let mut found = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        if line.trim() != "path: |" {
            continue;
        }
        let paths: BTreeSet<String> = lines[index + 1..]
            .iter()
            .map(|line| line.trim())
            .take_while(|line| line.starts_with("~/") || line.starts_with("${{ runner.temp }}/"))
            .map(str::to_owned)
            .collect();
        if paths.contains("~/.local/share/mise") {
            found.push(paths);
        }
    }
    found
}

#[test]
fn the_generated_tools_cache_path_is_the_set_the_helper_stores() -> Result<(), Box<dyn Error>> {
    let files = expected_files(&view(FIRST_HELPER_WITH_THE_PROXIES, "")?)?;
    let workflow = files
        .get(&RepoPath::new(".github/workflows/ci.yml")?)
        .ok_or("the workflow was not rendered")?;
    let stored: BTreeSet<String> = HOME_PATHS
        .iter()
        .map(|path| match *path {
            ".cargo/bin" => format!("${{{{ runner.temp }}}}/{}", velnor_model::TOOLS_STAGE_DIR),
            other => format!("~/{other}"),
        })
        .collect();
    let generated = tools_cache_paths(workflow);
    assert!(
        !generated.is_empty(),
        "the workflow has no tools cache path"
    );
    for paths in generated {
        assert_eq!(paths, stored);
    }
    Ok(())
}
