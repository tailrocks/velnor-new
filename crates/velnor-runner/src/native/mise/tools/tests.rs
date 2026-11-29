// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::os::unix::fs::symlink;
use std::path::PathBuf;

use super::*;

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("velnor-tools-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root)
            .unwrap_or_else(|error| panic!("create the scratch: {error}"));
        Self(root)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn open_tools_refuses_a_tools_path_that_is_a_link() {
    let scratch = Scratch::new("link");
    let real = scratch.0.join("real");
    let link = scratch.0.join("link");
    std::fs::create_dir(&real).unwrap_or_else(|error| panic!("create the store: {error}"));
    symlink(&real, &link).unwrap_or_else(|error| panic!("create the link: {error}"));

    let message = match open_tools(&link) {
        Err(ExecError::Invalid(message)) => message,
        Err(other) => panic!("expected ExecError::Invalid, got {other}"),
        Ok(opened) => panic!("the store was opened: {}", opened.is_some()),
    };

    assert!(message.contains("is reached through a link"), "{message}");
    assert!(
        message.contains("the tools store path must not contain links"),
        "{message}"
    );
}

#[test]
fn open_tools_returns_none_for_a_missing_path() {
    let scratch = Scratch::new("missing");

    let opened = open_tools(&scratch.0.join("absent"));

    assert!(matches!(opened, Ok(None)));
}
