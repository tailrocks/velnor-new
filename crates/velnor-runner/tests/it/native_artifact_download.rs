// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use anyhow::Result;

use super::artifact_support::{JOB_RUN, OLD_JOB, output, read_file, run_job, zip_of};
use super::exec_support::Scratch;
use super::fake_results::FakeResults;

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
