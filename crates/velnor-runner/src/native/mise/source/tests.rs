// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::os::unix::fs::{MetadataExt, symlink};

use super::super::testing::Scratch;
use super::super::tools::{Trust, open_tools_with};
use super::*;

pub(super) fn key() -> ToolsKey {
    ToolsKey::of("linux-arm64", "2026.11.10", b"lockfile_version = 3\n", None)
}

pub(super) fn open(root: &Path) -> Option<Tools> {
    let owner = std::fs::metadata(root).map_or(0, |stats| stats.uid());
    let trust = Trust {
        owner,
        anchor: root.to_path_buf(),
    };
    open_tools_with(root, &trust).unwrap_or_else(|error| panic!("open the tools root: {error}"))
}

pub(super) fn make(path: &Path) {
    std::fs::create_dir_all(path)
        .unwrap_or_else(|error| panic!("create {}: {error}", path.display()));
}

pub(super) fn ready(tools: &Path) -> bool {
    host_ready(open(tools).as_ref(), &key()).unwrap_or_else(|error| panic!("host_ready: {error}"))
}

#[test]
fn a_ready_file_selects_the_host_store() {
    let scratch = Scratch::new("ready-file");
    let tools = scratch.0.join("tools");
    make(&tools.join(key().as_str()));
    std::fs::write(tools.join(key().as_str()).join(".ready"), "")
        .unwrap_or_else(|error| panic!("write .ready: {error}"));

    assert!(ready(&tools));
}

#[test]
fn a_missing_tools_dir_or_ready_file_selects_the_job_home() {
    let scratch = Scratch::new("ready-missing");
    let tools = scratch.0.join("tools");

    assert!(open(&tools).is_none());
    assert!(!host_ready(None, &key()).unwrap_or_else(|error| panic!("host_ready: {error}")));
    make(&tools);
    assert!(!ready(&tools));
    make(&tools.join(key().as_str()));
    assert!(!ready(&tools));
}

#[test]
fn a_ready_link_or_directory_selects_the_job_home() {
    let scratch = Scratch::new("ready-link");
    let tools = scratch.0.join("tools");
    let directory = tools.join(key().as_str());
    make(&directory);
    let target = scratch.0.join("elsewhere");
    std::fs::write(&target, "").unwrap_or_else(|error| panic!("write the target: {error}"));

    symlink(&target, directory.join(".ready"))
        .unwrap_or_else(|error| panic!("link .ready: {error}"));
    assert!(!ready(&tools), "a .ready link was accepted");

    std::fs::remove_file(directory.join(".ready"))
        .unwrap_or_else(|error| panic!("remove the link: {error}"));
    make(&directory.join(".ready"));
    assert!(!ready(&tools), "a .ready directory was accepted");

    let real = scratch.0.join("real");
    make(&real);
    std::fs::write(real.join(".ready"), "")
        .unwrap_or_else(|error| panic!("write the real .ready: {error}"));
    std::fs::remove_dir_all(&directory).unwrap_or_else(|error| panic!("remove the key: {error}"));
    symlink(&real, &directory).unwrap_or_else(|error| panic!("link the key: {error}"));
    assert!(!ready(&tools), "a linked key directory was accepted");
}

#[tokio::test]
async fn create_homes_refuses_a_link_at_a_leaf_and_writes_nothing_through_it() {
    let scratch = Scratch::new("homes-link");
    let home = scratch.0.join("home");
    let outside = scratch.0.join("outside");
    make(&outside);
    make(&home.join(".local/share"));
    symlink(&outside, home.join(".local/share/mise")).unwrap_or_else(|error| panic!("{error}"));
    let install = Install {
        tools: scratch.0.join("tools"),
        binary: home.join(".local/share/velnor/mise/x/mise"),
        store: StoreEnv {
            bin: home.join(".local/share/velnor/mise/x"),
            data: home.join(".local/share/mise"),
            shims: scratch.0.join("shims"),
            cargo_home: home.join(".cargo"),
            rustup_home: home.join(".rustup"),
        },
        exports: Vec::new(),
    };

    let result = install.create_homes_below(&home).await;

    assert!(matches!(result, Err(ExecError::Invalid(_))), "{result:?}");
    assert_eq!(scratch.entries("outside"), Vec::<String>::new());
}
