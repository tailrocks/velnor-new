// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::Path;

use anyhow::Result;

use super::artifact_support::{Env, entries_of, error_lines, run_job_env};
use super::exec_support::{Ran, Scratch};
use super::fake_results::FakeResults;
use super::job_roots_support::Layout;

fn process_with_swap(
    layout: &Layout,
    component: &str,
    target: &Path,
) -> Result<Vec<(String, String)>> {
    let root = fs::canonicalize(&layout.workspace)?;
    let at = root.join(component);
    let target = fs::canonicalize(target)?;
    let mut process = layout.process();
    process.push(("VELNOR_TEST_SWAP_COMPONENT".to_owned(), Layout::text(&at)));
    process.push(("VELNOR_TEST_SWAP_TARGET".to_owned(), Layout::text(&target)));
    Ok(process)
}

fn upload(scratch: &Scratch, url: &str, path: &str, process: &[(String, String)]) -> Result<Ran> {
    let process: Vec<(&str, &str)> = process
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    run_job_env(
        scratch,
        "artifact_upload",
        url,
        &[("name", "bundle"), ("path", path)],
        Env {
            process: &process,
            ..Env::default()
        },
    )
}

fn is_symlink(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_symlink())
}

fn moved_original(layout: &Layout) -> Result<Vec<u8>> {
    Ok(fs::read(layout.workspace.join("a.swapped/b/file.txt"))?)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_directory_swapped_for_a_link_outside_is_refused() -> Result<()> {
    let fake = FakeResults::start().await?;
    let scratch = Scratch::new()?;
    let layout = Layout::of(&scratch)?;
    fs::create_dir_all(layout.workspace.join("a/b"))?;
    fs::write(layout.workspace.join("a/b/file.txt"), b"original")?;
    let process = process_with_swap(&layout, "a", &layout.outside)?;
    let ran = upload(&scratch, &fake.url(), "a/b/file.txt", &process)?;
    let mut problems = layout.refusal_problems(&ran, "directory swap", "a/b/file.txt")?;
    problems.extend(layout.reason_problems(
        &ran,
        "directory swap",
        "outside the directories a job may use",
    )?);
    if !is_symlink(&layout.workspace.join("a")) {
        problems.push("directory swap: a is not a symlink".to_owned());
    }
    if moved_original(&layout)? != b"original" {
        problems.push("directory swap: the moved directory lost its file".to_owned());
    }
    if layout.outside_listing()? != Layout::untouched() {
        problems.push("directory swap: the outside tree changed".to_owned());
    }
    if !fake.calls("CreateArtifact")?.is_empty() || !fake.artifacts()?.is_empty() {
        problems.push("directory swap: an artifact was created".to_owned());
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_directory_swapped_for_an_inside_link_is_followed() -> Result<()> {
    let fake = FakeResults::start().await?;
    let scratch = Scratch::new()?;
    let layout = Layout::of(&scratch)?;
    fs::create_dir_all(layout.workspace.join("a/b"))?;
    fs::write(layout.workspace.join("a/b/file.txt"), b"original")?;
    fs::create_dir_all(layout.workspace.join("other/b"))?;
    fs::write(layout.workspace.join("other/b/file.txt"), b"followed")?;
    let process = process_with_swap(&layout, "a", &layout.workspace.join("other"))?;
    let ran = upload(&scratch, &fake.url(), "a/b/file.txt", &process)?;
    assert_eq!(ran.code, Some(0), "{}", ran.stdout);
    let stored = fake.artifacts()?;
    assert_eq!(stored.len(), 1);
    assert_eq!(
        entries_of(&stored[0].zip)?,
        [("file.txt".to_owned(), b"followed".to_vec())]
    );
    assert!(is_symlink(&layout.workspace.join("a")));
    assert_eq!(moved_original(&layout)?, b"original");
    assert_eq!(layout.outside_listing()?, Layout::untouched());
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_file_swapped_for_a_link_outside_is_refused() -> Result<()> {
    let fake = FakeResults::start().await?;
    let scratch = Scratch::new()?;
    let layout = Layout::of(&scratch)?;
    fs::create_dir_all(layout.workspace.join("a/b"))?;
    fs::write(layout.workspace.join("a/b/file.txt"), b"original")?;
    fs::write(layout.outside.join("secret.txt"), b"secret")?;
    let process = process_with_swap(&layout, "a/b/file.txt", &layout.outside.join("secret.txt"))?;
    let ran = upload(&scratch, &fake.url(), "a/b/file.txt", &process)?;
    let mut problems = Vec::new();
    if ran.code != Some(1) {
        problems.push(format!("file swap: exit {:?}", ran.code));
    }
    let workspace = Layout::text(&layout.workspace);
    if !error_lines(&ran.stdout).iter().any(|line| {
        line.contains("a/b/file.txt")
            && line.contains(&workspace)
            && line.contains("outside the directories a job may use")
    }) {
        problems.push(format!("file swap: missing refusal line\n{}", ran.stdout));
    }
    if !is_symlink(&layout.workspace.join("a/b/file.txt")) {
        problems.push("file swap: the file is not a symlink".to_owned());
    }
    if fs::read(layout.workspace.join("a/b/file.txt.swapped"))? != b"original" {
        problems.push("file swap: the moved file lost its bytes".to_owned());
    }
    let mut untouched = Layout::untouched();
    untouched.push(("secret.txt".to_owned(), b"secret".to_vec()));
    untouched.sort();
    if layout.outside_listing()? != untouched {
        problems.push("file swap: the outside tree changed".to_owned());
    }
    if !fake.calls("CreateArtifact")?.is_empty() || !fake.artifacts()?.is_empty() {
        problems.push("file swap: an artifact was created".to_owned());
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}
