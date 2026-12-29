// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use anyhow::{Context, Result};

use super::artifact_support::{
    Env, JOB_RUN, OLD_JOB, output, read_file, run_job, run_job_env, zip_of,
};
use super::exec_support::Scratch;
use super::fake_results::FakeResults;
use super::job_roots_support::Layout;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn download_reports_the_lexical_path_for_a_semantically_equivalent_parent_step() -> Result<()>
{
    let fake = FakeResults::start().await?;
    fake.seed(
        "bundle",
        JOB_RUN,
        OLD_JOB,
        zip_of(&[("a.txt", b"artifact")])?,
    )?;
    let scratch = Scratch::new()?;
    std::fs::create_dir_all(scratch.workspace().join("sub"))?;
    std::fs::create_dir_all(scratch.workspace().join("real"))?;
    std::os::unix::fs::symlink("real", scratch.workspace().join("link"))?;
    let ran = run_job(
        &scratch,
        "artifact_download",
        &fake.url(),
        &[("pattern", "bundle"), ("path", "sub/../link")],
    )?;
    assert_eq!(ran.code, Some(0), "{}", ran.stdout);
    assert_eq!(
        read_file(scratch.workspace().join("real/a.txt"))?,
        b"artifact"
    );
    assert_eq!(
        output(&ran, "download-path"),
        Some(
            scratch
                .workspace()
                .join("link")
                .to_string_lossy()
                .into_owned()
        )
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn download_reports_the_resolved_path_before_a_parent_step_after_a_symlink() -> Result<()> {
    let fake = FakeResults::start().await?;
    fake.seed(
        "bundle",
        JOB_RUN,
        OLD_JOB,
        zip_of(&[("a.txt", b"artifact")])?,
    )?;
    let scratch = Scratch::new()?;
    std::fs::create_dir_all(scratch.workspace().join("nested/child"))?;
    std::os::unix::fs::symlink("nested/child", scratch.workspace().join("link"))?;
    let ran = run_job(
        &scratch,
        "artifact_download",
        &fake.url(),
        &[("pattern", "bundle"), ("path", "link/../out")],
    )?;
    assert_eq!(ran.code, Some(0), "{}", ran.stdout);
    assert_eq!(
        read_file(scratch.workspace().join("nested/out/a.txt"))?,
        b"artifact"
    );
    assert!(!scratch.workspace().join("out").exists());
    assert_eq!(
        output(&ran, "download-path"),
        Some(
            scratch
                .workspace()
                .canonicalize()?
                .join("nested/out")
                .to_string_lossy()
                .into_owned()
        )
    );
    Ok(())
}

struct Writable(PathBuf);

impl Drop for Writable {
    fn drop(&mut self) {
        let _ = fs::set_permissions(&self.0, fs::Permissions::from_mode(0o755));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn download_into_a_renamed_temp_root_reports_the_directory_holding_the_artifact() -> Result<()>
{
    let fake = FakeResults::start().await?;
    fake.seed(
        "bundle",
        JOB_RUN,
        OLD_JOB,
        zip_of(&[("a.txt", b"artifact")])?,
    )?;
    let scratch = Scratch::new()?;
    let layout = Layout::of(&scratch)?;
    fs::set_permissions(&layout.outside, fs::Permissions::from_mode(0o555))?;
    let _guard = Writable(layout.outside.clone());
    let script = format!(
        "mv \"$RUNNER_TEMP\" \"$RUNNER_TEMP.moved\"\nln -s '{}' \"$RUNNER_TEMP\"",
        layout.outside.to_string_lossy()
    );
    let owned = layout.process();
    let process: Vec<(&str, &str)> = owned
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    let target = layout.temp.join("restored");
    let target_text = target.to_string_lossy().into_owned();
    let ran = run_job_env(
        &scratch,
        "artifact_download",
        &fake.url(),
        &[("pattern", "bundle"), ("path", &target_text)],
        Env {
            process: &process,
            script_before: Some(&script),
            ..Env::default()
        },
    )?;
    assert_eq!(ran.code, Some(0), "{}", ran.stdout);
    let mut moved = layout.temp.clone().into_os_string();
    moved.push(".moved");
    let moved_root = PathBuf::from(moved).join("restored");
    assert_eq!(read_file(moved_root.join("a.txt"))?, b"artifact");
    let reported = output(&ran, "download-path").context("download-path output")?;
    assert_eq!(
        fs::canonicalize(&reported)?,
        fs::canonicalize(&moved_root)?,
        "{}",
        ran.stdout
    );
    assert_eq!(
        read_file(PathBuf::from(&reported).join("a.txt"))?,
        b"artifact"
    );
    assert_eq!(layout.outside_listing()?, Layout::untouched());
    Ok(())
}
