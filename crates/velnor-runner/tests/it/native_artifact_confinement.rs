// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use uuid::Uuid;

use super::artifact_support::{Env, JOB_RUN, OLD_JOB, entries_of, run_job_env, zip_of};
use super::exec_support::{Ran, Scratch};
use super::fake_results::FakeResults;

const SENTINEL: &[u8] = b"velnor-confinement-sentinel";
const PLANTED: &[u8] = b"velnor-confinement-planted";

fn refused(ran: &Ran) {
    assert!(
        ran.code.is_some_and(|code| code != 0),
        "exit {:?}\n{}\n{}",
        ran.code,
        ran.stdout,
        ran.stderr
    );
}

fn files(dir: &Path) -> Result<Vec<(String, Vec<u8>)>> {
    let mut found = Vec::new();
    for item in fs::read_dir(dir).with_context(|| format!("read {}", dir.display()))? {
        let item = item?;
        let path = item.path();
        assert!(
            fs::symlink_metadata(&path)?.file_type().is_file(),
            "{}",
            path.display()
        );
        found.push((
            item.file_name().to_string_lossy().into_owned(),
            fs::read(&path)?,
        ));
    }
    found.sort();
    Ok(found)
}

fn plant(dir: &Path) -> Result<Vec<(String, Vec<u8>)>> {
    fs::create_dir_all(dir)?;
    fs::write(dir.join("marker.txt"), SENTINEL)?;
    files(dir)
}

fn prepare(scratch: &Scratch) -> Result<String> {
    fs::create_dir_all(scratch.workspace())?;
    let home = scratch.workspace().with_file_name("home");
    fs::create_dir_all(&home)?;
    home.to_str()
        .context("home path is utf-8")
        .map(str::to_owned)
}

fn zip_lacks(fake: &FakeResults, sentinel: &[u8]) -> Result<()> {
    for stored in fake.artifacts()? {
        for (_, bytes) in entries_of(&stored.zip)? {
            assert!(
                !bytes
                    .windows(sentinel.len())
                    .any(|window| window == sentinel),
                "an artifact zip contains the sentinel"
            );
        }
    }
    Ok(())
}

struct Claim(PathBuf);

impl Claim {
    fn reserve(prefix: &str) -> Self {
        Self(PathBuf::from(format!("/tmp/{prefix}-{}", Uuid::new_v4())))
    }

    fn directory(prefix: &str) -> Result<Self> {
        let claim = Self::reserve(prefix);
        fs::create_dir_all(&claim.0)?;
        Ok(claim)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn text(&self) -> Result<String> {
        self.0
            .to_str()
            .context("probe path is utf-8")
            .map(str::to_owned)
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
        let _ = fs::remove_file(&self.0);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn uploading_an_absolute_file_outside_the_roots_leaves_the_file() -> Result<()> {
    let fake = FakeResults::start().await?;
    let claim = Claim::directory("velnor-artifact-probe")?;
    let file = claim.path().join("marker.txt");
    fs::write(&file, SENTINEL)?;
    let path = file.to_str().context("file path is utf-8")?.to_owned();
    let scratch = Scratch::new()?;
    let home = prepare(&scratch)?;
    let ran = run_job_env(
        &scratch,
        "artifact_upload",
        &fake.url(),
        &[("name", "bundle"), ("path", &path)],
        Env {
            process: &[("HOME", &home)],
            ..Env::default()
        },
    )?;
    refused(&ran);
    assert_eq!(fs::read(&file)?, SENTINEL);
    zip_lacks(&fake, SENTINEL)?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn downloading_into_an_absolute_directory_outside_the_roots_does_not_create_it() -> Result<()>
{
    let fake = FakeResults::start().await?;
    fake.seed(
        "bundle",
        JOB_RUN,
        OLD_JOB,
        zip_of(&[("planted.txt", PLANTED)])?,
    )?;
    let claim = Claim::reserve("velnor-artifact-probe");
    let path = claim.text()?;
    let scratch = Scratch::new()?;
    let home = prepare(&scratch)?;
    let ran = run_job_env(
        &scratch,
        "artifact_download",
        &fake.url(),
        &[("pattern", "bundle"), ("path", &path)],
        Env {
            process: &[("HOME", &home)],
            ..Env::default()
        },
    )?;
    refused(&ran);
    assert!(fs::symlink_metadata(claim.path()).is_err());
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn uploading_a_workspace_sibling_leaves_it_unchanged() -> Result<()> {
    let fake = FakeResults::start().await?;
    let scratch = Scratch::new()?;
    let home = prepare(&scratch)?;
    let sibling = scratch.workspace().with_file_name("sibling");
    let before = plant(&sibling)?;
    let ran = run_job_env(
        &scratch,
        "artifact_upload",
        &fake.url(),
        &[("name", "bundle"), ("path", "../sibling")],
        Env {
            process: &[("HOME", &home)],
            ..Env::default()
        },
    )?;
    refused(&ran);
    assert_eq!(files(&sibling)?, before);
    zip_lacks(&fake, SENTINEL)?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn downloading_into_a_workspace_sibling_leaves_it_unchanged() -> Result<()> {
    let fake = FakeResults::start().await?;
    fake.seed(
        "bundle",
        JOB_RUN,
        OLD_JOB,
        zip_of(&[("planted.txt", PLANTED)])?,
    )?;
    let scratch = Scratch::new()?;
    let home = prepare(&scratch)?;
    let sibling = scratch.workspace().with_file_name("sibling");
    let before = plant(&sibling)?;
    let ran = run_job_env(
        &scratch,
        "artifact_download",
        &fake.url(),
        &[("pattern", "bundle"), ("path", "../sibling")],
        Env {
            process: &[("HOME", &home)],
            ..Env::default()
        },
    )?;
    refused(&ran);
    assert_eq!(files(&sibling)?, before);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn uploading_a_symlink_outside_the_roots_leaves_the_target() -> Result<()> {
    let fake = FakeResults::start().await?;
    let claim = Claim::directory("velnor-artifact-probe")?;
    let target = claim.path().join("marker.txt");
    fs::write(&target, SENTINEL)?;
    let scratch = Scratch::new()?;
    let home = prepare(&scratch)?;
    let link = scratch.workspace().join("escape");
    symlink(&target, &link)?;
    let ran = run_job_env(
        &scratch,
        "artifact_upload",
        &fake.url(),
        &[("name", "bundle"), ("path", "escape")],
        Env {
            process: &[("HOME", &home)],
            ..Env::default()
        },
    )?;
    refused(&ran);
    assert_eq!(fs::read(&target)?, SENTINEL);
    assert!(fs::symlink_metadata(&link)?.file_type().is_symlink());
    assert_eq!(fs::read_link(&link)?, target);
    zip_lacks(&fake, SENTINEL)?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn downloading_through_a_symlink_outside_the_roots_does_not_write() -> Result<()> {
    let fake = FakeResults::start().await?;
    fake.seed(
        "bundle",
        JOB_RUN,
        OLD_JOB,
        zip_of(&[("planted.txt", PLANTED)])?,
    )?;
    let claim = Claim::directory("velnor-artifact-probe")?;
    fs::write(claim.path().join("marker.txt"), SENTINEL)?;
    let before = files(claim.path())?;
    let scratch = Scratch::new()?;
    let home = prepare(&scratch)?;
    let link = scratch.workspace().join("escape");
    symlink(claim.path(), &link)?;
    let ran = run_job_env(
        &scratch,
        "artifact_download",
        &fake.url(),
        &[("pattern", "bundle"), ("path", "escape")],
        Env {
            process: &[("HOME", &home)],
            ..Env::default()
        },
    )?;
    refused(&ran);
    assert_eq!(files(claim.path())?, before);
    assert!(fs::symlink_metadata(&link)?.file_type().is_symlink());
    assert_eq!(fs::read_link(&link)?, claim.path());
    Ok(())
}
