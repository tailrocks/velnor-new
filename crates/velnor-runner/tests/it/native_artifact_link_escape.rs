// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use super::artifact_support::{Env, JOB_RUN, OLD_JOB, run_job_env, zip_of};
use super::exec_support::{Ran, Scratch};
use super::fake_results::FakeResults;
const SENTINEL: &[u8] = b"velnor-confinement-sentinel";
const PLANTED: &[u8] = b"velnor-confinement-planted";
const REFUSAL: &str = "path resolves outside the job workspace:";
const SWAP: &str = "set -eu\nws=\"$PWD\"\nparent=$(dirname \"$ws\")\nmv \"$ws\" \"$parent/workspace-kept\"\nln -s \"$parent/outside\" \"$ws\"\n";

fn refused(ran: &Ran) {
    assert!(
        ran.code.is_some_and(|code| code != 0),
        "exit {:?}\n{}",
        ran.code,
        ran.stdout
    );
}

fn refusal_path(ran: &Ran) -> Result<String> {
    ran.stdout
        .lines()
        .find_map(|line| {
            let text = line.strip_prefix("::error::").unwrap_or(line);
            text.strip_prefix(REFUSAL)
                .map(|path| path.trim().to_owned())
        })
        .with_context(|| format!("missing refusal\n{}", ran.stdout))
}

fn names(dir: &Path) -> Result<Vec<String>> {
    let mut found = Vec::new();
    for item in fs::read_dir(dir).with_context(|| format!("read {}", dir.display()))? {
        found.push(item?.file_name().to_string_lossy().into_owned());
    }
    found.sort();
    Ok(found)
}

fn plant_escape(scratch: &Scratch) -> Result<(PathBuf, PathBuf)> {
    let workspace = scratch.workspace();
    let parent = workspace.parent().context("workspace parent")?;
    let plant = parent.join("plant");
    let sentinel = parent.join("sentinel");
    fs::create_dir_all(&plant)?;
    fs::write(&sentinel, SENTINEL)?;
    symlink("../sentinel", plant.join("escape"))?;
    symlink(&plant, workspace.join("a"))?;
    Ok((plant, sentinel))
}

fn home_of(scratch: &Scratch) -> Result<String> {
    let home = scratch.workspace().with_file_name("home");
    fs::create_dir_all(scratch.workspace())?;
    fs::create_dir_all(&home)?;
    home.to_str()
        .context("home path is utf-8")
        .map(str::to_owned)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn uploading_a_relative_symlink_escape_leaves_the_sentinel() -> Result<()> {
    let fake = FakeResults::start().await?;
    let scratch = Scratch::new()?;
    let home = home_of(&scratch)?;
    let (plant, sentinel) = plant_escape(&scratch)?;
    let canonical = fs::canonicalize(&sentinel)?;
    let ran = run_job_env(
        &scratch,
        "artifact_upload",
        &fake.url(),
        &[("name", "bundle"), ("path", "a/escape")],
        Env {
            process: &[("HOME", &home)],
            ..Env::default()
        },
    )?;
    refused(&ran);
    assert!(ran.has_line("step 1 failed"), "{}", ran.stdout);
    assert_eq!(refusal_path(&ran)?, canonical.to_string_lossy());
    assert_eq!(fs::read(&sentinel)?, SENTINEL);
    assert_eq!(names(&plant)?, vec!["escape".to_owned()]);
    for stored in fake.artifacts()? {
        for (_, bytes) in super::artifact_support::entries_of(&stored.zip)? {
            assert!(
                !bytes
                    .windows(SENTINEL.len())
                    .any(|window| window == SENTINEL),
                "an artifact zip contains the sentinel"
            );
        }
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn downloading_a_relative_symlink_escape_does_not_write_the_member() -> Result<()> {
    let fake = FakeResults::start().await?;
    fake.seed(
        "bundle",
        JOB_RUN,
        OLD_JOB,
        zip_of(&[("planted.txt", PLANTED)])?,
    )?;
    let scratch = Scratch::new()?;
    let home = home_of(&scratch)?;
    let (plant, sentinel) = plant_escape(&scratch)?;
    let before = names(&plant)?;
    let canonical = fs::canonicalize(&sentinel)?;
    let ran = run_job_env(
        &scratch,
        "artifact_download",
        &fake.url(),
        &[("pattern", "bundle"), ("path", "a/escape")],
        Env {
            process: &[("HOME", &home)],
            ..Env::default()
        },
    )?;
    refused(&ran);
    assert!(ran.has_line("step 1 failed"), "{}", ran.stdout);
    assert_eq!(refusal_path(&ran)?, canonical.to_string_lossy());
    assert!(
        ran.stdout
            .lines()
            .all(|line| !line.starts_with("Unable to download artifact(s):")),
        "{}",
        ran.stdout
    );
    assert_eq!(fs::read(&sentinel)?, SENTINEL);
    assert_eq!(names(&plant)?, before);
    let parent = plant.parent().context("plant parent")?;
    assert!(!plant.join("planted.txt").exists());
    assert!(!parent.join("planted.txt").exists());
    assert!(!sentinel.with_file_name("planted.txt").exists());
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn uploading_after_the_workspace_root_becomes_a_symlink_names_the_workspace() -> Result<()> {
    let fake = FakeResults::start().await?;
    let scratch = Scratch::new()?;
    let home = home_of(&scratch)?;
    let outside = scratch.workspace().with_file_name("outside");
    fs::create_dir_all(&outside)?;
    let sentinel = outside.join("sentinel");
    fs::write(&sentinel, SENTINEL)?;
    let path = sentinel.to_str().context("sentinel path is utf-8")?;
    let ran = run_job_env(
        &scratch,
        "artifact_upload",
        &fake.url(),
        &[("name", "bundle"), ("path", path)],
        Env {
            process: &[("HOME", &home)],
            script_before: Some(SWAP),
            ..Env::default()
        },
    )?;
    refused(&ran);
    assert!(ran.has_line("step 1 succeeded"), "{}", ran.stdout);
    assert!(ran.has_line("step 2 failed"), "{}", ran.stdout);
    let workspace = scratch.workspace();
    assert!(fs::symlink_metadata(&workspace)?.file_type().is_symlink());
    assert_eq!(
        fs::canonicalize(fs::read_link(&workspace)?)?,
        fs::canonicalize(&outside)?
    );
    assert_eq!(fs::read(&sentinel)?, SENTINEL);
    let named = refusal_path(&ran)?;
    let parent = workspace.parent().context("workspace parent")?;
    let resolved = fs::canonicalize(parent)?.join(workspace.file_name().context("workspace name")?);
    assert!(
        named == workspace.to_string_lossy() || named == resolved.to_string_lossy(),
        "named {named}\n{}",
        ran.stdout
    );
    assert!(!named.contains("sentinel"));
    assert!(!ran.stdout.lines().any(|line| line == "No files were found"));
    for stored in fake.artifacts()? {
        for (_, bytes) in super::artifact_support::entries_of(&stored.zip)? {
            assert!(
                !bytes
                    .windows(SENTINEL.len())
                    .any(|window| window == SENTINEL),
                "an artifact zip contains the sentinel"
            );
        }
    }
    Ok(())
}
