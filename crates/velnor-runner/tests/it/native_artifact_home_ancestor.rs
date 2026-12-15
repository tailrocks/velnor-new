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

struct Probe {
    created: PathBuf,
    root: PathBuf,
}

impl Probe {
    fn create() -> Result<Self> {
        let created = PathBuf::from(format!("/tmp/velnor-home-ancestor-{}", Uuid::new_v4()));
        fs::create_dir_all(&created)?;
        let root = match fs::canonicalize(&created) {
            Ok(root) => root,
            Err(error) => {
                let _ = fs::remove_dir_all(&created);
                return Err(error.into());
            }
        };
        let probe = Self { created, root };
        probe.layout()?;
        Ok(probe)
    }

    fn layout(&self) -> Result<()> {
        fs::create_dir_all(self.created.join("deep/a/b/c/foo"))?;
        symlink("deep/a/b/c", self.created.join("link"))?;
        fs::create_dir_all(self.created.join("secret"))?;
        fs::write(self.created.join("secret/marker.txt"), SENTINEL)?;
        symlink(&self.created, self.created.join("alias"))?;
        fs::create_dir_all(self.created.join("home"))?;
        fs::write(self.created.join("home/note.txt"), b"alias-marker")?;
        Ok(())
    }

    fn exists_home(&self) -> String {
        format!("{}/link/foo/../..", self.root.display())
    }

    fn missing_home(&self) -> String {
        format!("{}/link/missing/../..", self.root.display())
    }

    fn sentinel(&self) -> PathBuf {
        self.root.join("secret/marker.txt")
    }
}

impl Drop for Probe {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.created);
    }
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

async fn upload_outside(home: &str, file: &Path) -> Result<()> {
    let fake = FakeResults::start().await?;
    let scratch = Scratch::new()?;
    fs::create_dir_all(scratch.workspace())?;
    let path = file.to_str().context("file path is utf-8")?.to_owned();
    let ran = run_job_env(
        &scratch,
        "artifact_upload",
        &fake.url(),
        &[("name", "bundle"), ("path", &path)],
        Env {
            process: &[("HOME", home)],
            ..Env::default()
        },
    )?;
    left_outside(&ran, &fake, file)
}

async fn upload_workspace(home: &str) -> Result<()> {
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
            process: &[("HOME", home)],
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
async fn uploading_when_home_resolves_through_an_ancestor_link_leaves_the_outside_file()
-> Result<()> {
    let probe = Probe::create()?;
    upload_outside(&probe.exists_home(), &probe.sentinel()).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn uploading_when_a_missing_home_lands_through_an_ancestor_link_leaves_the_outside_file()
-> Result<()> {
    let probe = Probe::create()?;
    upload_outside(&probe.missing_home(), &probe.sentinel()).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn uploading_a_workspace_file_still_works_when_home_resolves_through_an_ancestor_link()
-> Result<()> {
    let probe = Probe::create()?;
    upload_workspace(&probe.exists_home()).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn uploading_a_workspace_file_still_works_when_a_missing_home_lands_through_an_ancestor_link()
-> Result<()> {
    let probe = Probe::create()?;
    upload_workspace(&probe.missing_home()).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn uploading_a_file_inside_the_resolved_home_still_works() -> Result<()> {
    let probe = Probe::create()?;
    let fake = FakeResults::start().await?;
    let scratch = Scratch::new()?;
    fs::create_dir_all(scratch.workspace())?;
    let file = probe.root.join("deep/a/b/inside.txt");
    fs::write(&file, b"inside-marker")?;
    let path = file.to_str().context("inside path is utf-8")?.to_owned();
    let home = probe.exists_home();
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
    assert_eq!(ran.code, Some(0), "{}", ran.stdout);
    assert_eq!(
        entries_of(&fake.artifacts()?[0].zip)?,
        [("inside.txt".to_owned(), b"inside-marker".to_vec())]
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn uploading_through_the_lexical_home_spelling_still_works() -> Result<()> {
    let probe = Probe::create()?;
    let fake = FakeResults::start().await?;
    let scratch = Scratch::new()?;
    fs::create_dir_all(scratch.workspace())?;
    let home = format!("{}/alias/home", probe.created.display());
    let path = format!("{}/alias/home/note.txt", probe.created.display());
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
    assert_eq!(ran.code, Some(0), "{}", ran.stdout);
    assert_eq!(
        entries_of(&fake.artifacts()?[0].zip)?,
        [("note.txt".to_owned(), b"alias-marker".to_vec())]
    );
    Ok(())
}
