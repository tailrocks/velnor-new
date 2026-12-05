// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};

use velnor_gen::{GenerateError, expected_files};
use velnor_model::RepoPath;

use crate::release_fixture::{APP, release_view};

type TestResult = Result<(), Box<dyn Error>>;

pub(crate) struct Scratch(pub(crate) PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).ok();
    }
}

pub(crate) fn copy_tree(from: &Path, to: &Path) -> TestResult {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

#[test]
fn rendering_a_release_refuses_a_tracked_symlink_on_a_root_s_cargo_config_path() -> TestResult {
    let mut view = release_view(&[APP], Some("[[binaries]]\npackage = \"app\"\n"))?;
    assert!(expected_files(&view).is_ok());
    view.symlinks.insert(RepoPath::new(".cargo")?);
    assert!(matches!(
        expected_files(&view),
        Err(GenerateError::Release(_))
    ));
    Ok(())
}
