// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;

use anyhow::{Context, Result};

use super::artifact_support::{Env, JOB_RUN, OLD_JOB, entries_of, run_job, run_job_env, zip_of};
use super::exec_support::{Ran, Scratch};
use super::fake_results::FakeResults;

const SENTINEL: &[u8] = b"velnor-confinement-sentinel";
const REFUSAL: &str = "path resolves outside the job workspace:";

fn home_of(scratch: &Scratch) -> Result<String> {
    fs::create_dir_all(scratch.workspace())?;
    let home = scratch.workspace().with_file_name("home");
    fs::create_dir_all(&home)?;
    home.to_str()
        .context("home path is utf-8")
        .map(str::to_owned)
}

fn left_outside(ran: &Ran, fake: &FakeResults, file: &Path) -> Result<()> {
    assert!(
        ran.code.is_some_and(|code| code != 0),
        "exit {:?}\n{}",
        ran.code,
        ran.stdout
    );
    assert!(ran.stdout.contains(REFUSAL), "{}", ran.stdout);
    assert_eq!(fs::read(file)?, SENTINEL);
    for stored in fake.artifacts()? {
        for (_, bytes) in entries_of(&stored.zip)? {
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
async fn uploading_through_a_dangling_symlink_climb_leaves_the_outside_file() -> Result<()> {
    let fake = FakeResults::start().await?;
    let scratch = Scratch::new()?;
    let home = home_of(&scratch)?;
    let sibling = scratch.workspace().with_file_name("sibling");
    fs::create_dir_all(&sibling)?;
    let marker = sibling.join("marker");
    fs::write(&marker, SENTINEL)?;
    symlink("absent/../../sibling", scratch.workspace().join("jump"))?;
    let path = "jump/marker";
    let ran = run_job_env(
        &scratch,
        "artifact_upload",
        &fake.url(),
        &[("name", "bundle"), ("path", path)],
        Env {
            process: &[("HOME", &home)],
            ..Env::default()
        },
    )?;
    left_outside(&ran, &fake, &marker)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn downloading_under_an_in_workspace_symlink_creates_the_missing_directory() -> Result<()> {
    let fake = FakeResults::start().await?;
    fake.seed(
        "bundle",
        JOB_RUN,
        OLD_JOB,
        zip_of(&[("note.txt", b"inside")])?,
    )?;
    let scratch = Scratch::new()?;
    fs::create_dir_all(scratch.workspace().join("real"))?;
    symlink("real", scratch.workspace().join("link"))?;
    let ran = run_job(
        &scratch,
        "artifact_download",
        &fake.url(),
        &[("pattern", "bundle"), ("path", "link/fresh")],
    )?;
    assert_eq!(ran.code, Some(0), "{}", ran.stdout);
    assert_eq!(
        fs::read(scratch.workspace().join("real/fresh/note.txt"))?,
        b"inside"
    );
    Ok(())
}
