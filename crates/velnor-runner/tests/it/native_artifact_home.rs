// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use super::artifact_support::{Env, entries_of, run_job_env};
use super::exec_support::{Ran, Scratch};
use super::fake_results::FakeResults;

const SENTINEL: &[u8] = b"velnor-confinement-sentinel";
const REFUSAL: &str = "path resolves outside the job workspace:";
const ROOT_HOME: &str = "printf 'HOME=/..\\n' >> \"$GITHUB_ENV\"\n";

fn home_of(scratch: &Scratch) -> Result<String> {
    fs::create_dir_all(scratch.workspace())?;
    let home = scratch.workspace().with_file_name("home");
    fs::create_dir_all(&home)?;
    home.to_str()
        .context("home path is utf-8")
        .map(str::to_owned)
}

fn plant_outside(scratch: &Scratch) -> Result<PathBuf> {
    let dir = scratch.workspace().with_file_name("outside");
    fs::create_dir_all(&dir)?;
    let file = dir.join("marker.txt");
    fs::write(&file, SENTINEL)?;
    Ok(file)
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
async fn uploading_after_github_env_sets_home_slash_dotdot_leaves_the_outside_file() -> Result<()> {
    let fake = FakeResults::start().await?;
    let scratch = Scratch::new()?;
    let home = home_of(&scratch)?;
    let file = plant_outside(&scratch)?;
    let path = file.to_str().context("file path is utf-8")?.to_owned();
    let ran = run_job_env(
        &scratch,
        "artifact_upload",
        &fake.url(),
        &[("name", "bundle"), ("path", &path)],
        Env {
            process: &[("HOME", &home)],
            script_before: Some(ROOT_HOME),
            ..Env::default()
        },
    )?;
    left_outside(&ran, &fake, &file)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn uploading_when_the_runner_home_is_slash_dotdot_leaves_the_outside_file() -> Result<()> {
    let fake = FakeResults::start().await?;
    let scratch = Scratch::new()?;
    let file = plant_outside(&scratch)?;
    let path = file.to_str().context("file path is utf-8")?.to_owned();
    let ran = run_job_env(
        &scratch,
        "artifact_upload",
        &fake.url(),
        &[("name", "bundle"), ("path", &path)],
        Env {
            process: &[("HOME", "/..")],
            ..Env::default()
        },
    )?;
    left_outside(&ran, &fake, &file)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn uploading_a_workspace_file_still_works_when_the_runner_home_is_slash_dotdot() -> Result<()>
{
    let fake = FakeResults::start().await?;
    let scratch = Scratch::new()?;
    fs::create_dir_all(scratch.workspace())?;
    fs::write(scratch.workspace().join("marker.txt"), b"workspace-marker")?;
    let ran = run_job_env(
        &scratch,
        "artifact_upload",
        &fake.url(),
        &[("name", "bundle"), ("path", "marker.txt")],
        Env {
            process: &[("HOME", "/..")],
            ..Env::default()
        },
    )?;
    assert_eq!(ran.code, Some(0), "{}", ran.stdout);
    assert_eq!(
        entries_of(&fake.artifacts()?[0].zip)?,
        [("marker.txt".to_owned(), b"workspace-marker".to_vec())]
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn uploading_after_github_env_points_home_at_another_directory_leaves_the_outside_file()
-> Result<()> {
    let fake = FakeResults::start().await?;
    let scratch = Scratch::new()?;
    let home = home_of(&scratch)?;
    let file = plant_outside(&scratch)?;
    let dir = file
        .parent()
        .context("outside directory")?
        .to_str()
        .context("outside path is utf-8")?;
    let path = file.to_str().context("file path is utf-8")?.to_owned();
    let script = format!("printf 'HOME={dir}\\n' >> \"$GITHUB_ENV\"\n");
    let ran = run_job_env(
        &scratch,
        "artifact_upload",
        &fake.url(),
        &[("name", "bundle"), ("path", &path)],
        Env {
            process: &[("HOME", &home)],
            script_before: Some(&script),
            ..Env::default()
        },
    )?;
    left_outside(&ran, &fake, &file)
}
