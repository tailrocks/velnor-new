// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::PathBuf;

use anyhow::Result;

use super::artifact_support::{JOB_RUN, OLD_JOB, read_file, run_job, zip_of};
use super::exec_support::Scratch;
use super::fake_results::FakeResults;

fn restored(scratch: &Scratch) -> Result<PathBuf> {
    let path = scratch.workspace().join("restored");
    std::fs::create_dir_all(&path)?;
    Ok(std::fs::canonicalize(path)?)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn download_resolves_an_absolute_link_inside_the_destination_from_the_root() -> Result<()> {
    let fake = FakeResults::start().await?;
    fake.seed(
        "ci-metrics-a",
        JOB_RUN,
        OLD_JOB,
        zip_of(&[("a/link/f", b"x")])?,
    )?;
    let scratch = Scratch::new()?;
    let destination = restored(&scratch)?;
    std::fs::create_dir_all(destination.join("a"))?;
    std::fs::create_dir_all(destination.join("real"))?;
    symlink(destination.join("real"), destination.join("a/link"))?;
    let ran = run_job(&scratch, "artifact_download", &fake.url(), &[])?;
    assert_eq!(ran.code, Some(0), "{}", ran.stdout);
    assert_eq!(read_file(destination.join("real/f"))?, b"x");
    assert!(!destination.join("a/real").exists());
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn download_does_not_write_through_a_hard_link_to_an_outside_file() -> Result<()> {
    let fake = FakeResults::start().await?;
    fake.seed("ci-metrics-a", JOB_RUN, OLD_JOB, zip_of(&[("h", b"new")])?)?;
    let scratch = Scratch::new()?;
    let destination = restored(&scratch)?;
    let victim = scratch.workspace().join("victim");
    std::fs::write(&victim, b"orig")?;
    std::fs::hard_link(&victim, destination.join("h"))?;
    let ran = run_job(&scratch, "artifact_download", &fake.url(), &[])?;
    assert_eq!(ran.code, Some(0), "{}", ran.stdout);
    assert_eq!(read_file(&victim)?, b"orig");
    assert_eq!(read_file(destination.join("h"))?, b"new");
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn download_refuses_a_member_nested_beyond_the_component_limit() -> Result<()> {
    let name = format!("{}f", "d/".repeat(128));
    let fake = FakeResults::start().await?;
    fake.seed("ci-metrics-a", JOB_RUN, OLD_JOB, zip_of(&[(&name, b"x")])?)?;
    let scratch = Scratch::new()?;
    let destination = restored(&scratch)?;
    let ran = run_job(&scratch, "artifact_download", &fake.url(), &[])?;
    assert_eq!(ran.code, Some(1), "{}", ran.stdout);
    assert!(
        ran.stdout
            .contains("is nested deeper than 128 path components"),
        "{}",
        ran.stdout
    );
    assert_eq!(std::fs::read_dir(&destination)?.count(), 0);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn download_extracts_into_a_destination_that_cannot_be_read() -> Result<()> {
    let fake = FakeResults::start().await?;
    fake.seed("ci-metrics-a", JOB_RUN, OLD_JOB, zip_of(&[("f", b"x")])?)?;
    let scratch = Scratch::new()?;
    let destination = restored(&scratch)?;
    std::fs::set_permissions(&destination, std::fs::Permissions::from_mode(0o300))?;
    let ran = run_job(&scratch, "artifact_download", &fake.url(), &[]);
    std::fs::set_permissions(&destination, std::fs::Permissions::from_mode(0o700))?;
    let ran = ran?;
    assert_eq!(ran.code, Some(0), "{}", ran.stdout);
    assert_eq!(read_file(destination.join("f"))?, b"x");
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn download_follows_a_chain_of_three_links_inside_the_destination() -> Result<()> {
    let fake = FakeResults::start().await?;
    fake.seed("ci-metrics-a", JOB_RUN, OLD_JOB, zip_of(&[("l1/f", b"x")])?)?;
    let scratch = Scratch::new()?;
    let destination = restored(&scratch)?;
    std::fs::create_dir_all(destination.join("real"))?;
    symlink("l2", destination.join("l1"))?;
    symlink("l3", destination.join("l2"))?;
    symlink("real", destination.join("l3"))?;
    let ran = run_job(&scratch, "artifact_download", &fake.url(), &[])?;
    assert_eq!(ran.code, Some(0), "{}", ran.stdout);
    assert_eq!(read_file(destination.join("real/f"))?, b"x");
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn download_resolves_a_parent_reference_inside_a_link_target() -> Result<()> {
    let fake = FakeResults::start().await?;
    fake.seed(
        "ci-metrics-a",
        JOB_RUN,
        OLD_JOB,
        zip_of(&[("a/up/f", b"x")])?,
    )?;
    let scratch = Scratch::new()?;
    let destination = restored(&scratch)?;
    std::fs::create_dir_all(destination.join("a"))?;
    std::fs::create_dir_all(destination.join("real"))?;
    symlink("../real", destination.join("a/up"))?;
    let ran = run_job(&scratch, "artifact_download", &fake.url(), &[])?;
    assert_eq!(ran.code, Some(0), "{}", ran.stdout);
    assert_eq!(read_file(destination.join("real/f"))?, b"x");
    assert!(!destination.join("a/real").exists());
    Ok(())
}
