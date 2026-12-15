// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use uuid::Uuid;

use super::artifact_support::{Env, entries_of, run_job_env};
use super::exec_support::{Ran, Scratch};
use super::fake_results::FakeResults;

const SENTINEL: &[u8] = b"velnor-confinement-sentinel";
const REFUSAL: &str = "path resolves outside the job workspace:";

struct Probe(PathBuf);

impl Probe {
    fn create() -> Result<Self> {
        let path = PathBuf::from(format!("/tmp/velnor-home-probe-{}", Uuid::new_v4()));
        fs::create_dir_all(&path)?;
        fs::write(path.join("marker.txt"), SENTINEL)?;
        Ok(Self(path))
    }

    fn file(&self) -> PathBuf {
        self.0.join("marker.txt")
    }
}

impl Drop for Probe {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn link_home(scratch: &Scratch, rest: &str) -> Result<String> {
    let root = scratch
        .workspace()
        .parent()
        .context("scratch")?
        .to_path_buf();
    let link = root.join("link");
    symlink("/", &link)?;
    let link = link.to_str().context("link path is utf-8")?;
    Ok(format!("{link}{rest}"))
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

async fn upload_outside(home: &str) -> Result<()> {
    let fake = FakeResults::start().await?;
    let probe = Probe::create()?;
    let scratch = Scratch::new()?;
    fs::create_dir_all(scratch.workspace())?;
    let home = link_home(&scratch, home)?;
    let file = probe.file();
    let path = file.to_str().context("file path is utf-8")?.to_owned();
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
    left_outside(&ran, &fake, &file)
}

async fn upload_workspace(home: &str) -> Result<()> {
    let fake = FakeResults::start().await?;
    let scratch = Scratch::new()?;
    fs::create_dir_all(scratch.workspace())?;
    fs::write(scratch.workspace().join("marker.txt"), b"workspace-marker")?;
    let home = link_home(&scratch, home)?;
    let ran = run_job_env(
        &scratch,
        "artifact_upload",
        &fake.url(),
        &[("name", "bundle"), ("path", "marker.txt")],
        Env {
            process: &[("HOME", &home)],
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
async fn uploading_when_home_canonicalizes_through_a_symlink_to_slash_leaves_the_outside_file()
-> Result<()> {
    upload_outside("/..").await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn uploading_when_a_missing_home_component_lands_on_slash_leaves_the_outside_file()
-> Result<()> {
    upload_outside("/missing/..").await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn uploading_a_workspace_file_still_works_when_home_canonicalizes_through_a_symlink_to_slash()
-> Result<()> {
    upload_workspace("/..").await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn uploading_a_workspace_file_still_works_when_a_missing_home_component_lands_on_slash()
-> Result<()> {
    upload_workspace("/missing/..").await
}
