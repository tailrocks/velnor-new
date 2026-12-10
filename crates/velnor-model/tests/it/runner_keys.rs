// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), Box<dyn Error>> {
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            rust_files(&path, out)?;
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
    Ok(())
}

fn runner_fields(source: &str) -> Vec<String> {
    source
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            let line = line
                .strip_prefix("pub ")
                .or_else(|| line.strip_prefix("pub(crate) "))?;
            let (name, ty) = line.split_once(':')?;
            let identifier = name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_');
            let runner_typed = ty.contains("RunnerLabel") || ty.contains("LaneRunner");
            (identifier && runner_typed && name.ends_with("runner")).then(|| name.to_owned())
        })
        .collect()
}

#[test]
fn every_runner_field_is_enumerated_by_runner_keys() -> Result<(), Box<dyn Error>> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rust_files(&root, &mut files)?;
    let enumerator = fs::read_to_string(root.join("repo_config/labels.rs"))?;
    let mut missing = Vec::new();
    for file in &files {
        let text = fs::read_to_string(file)?;
        for field in runner_fields(&text) {
            let listed = enumerator.contains(&format!("\"{field}\""))
                || enumerator.contains(&format!(".{field}\""));
            if !listed {
                missing.push(format!("{}: {field}", file.display()));
            }
        }
    }
    assert!(
        missing.is_empty(),
        "not enumerated by runner_keys(): {missing:?}"
    );
    Ok(())
}
