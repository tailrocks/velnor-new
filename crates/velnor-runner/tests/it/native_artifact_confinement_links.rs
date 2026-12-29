// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;

use anyhow::Result;

use super::artifact_support::{Env, JOB_RUN, OLD_JOB, error_lines, read_file, run_job_env, zip_of};
use super::exec_support::{Ran, Scratch};
use super::fake_results::FakeResults;
use super::job_roots_support::Layout;

struct Seeded {
    fake: FakeResults,
    scratch: Scratch,
    layout: Layout,
}

impl Seeded {
    async fn new() -> Result<Self> {
        let fake = FakeResults::start().await?;
        fake.seed(
            "bundle",
            JOB_RUN,
            OLD_JOB,
            zip_of(&[("a.txt", b"artifact")])?,
        )?;
        let scratch = Scratch::new()?;
        let layout = Layout::of(&scratch)?;
        Ok(Self {
            fake,
            scratch,
            layout,
        })
    }

    fn download(&self, home: &Path, path: &str) -> Result<Ran> {
        let home_text = Layout::text(home);
        let tool = Layout::text(&self.layout.tool);
        let process = [
            ("HOME", home_text.as_str()),
            ("RUNNER_TOOL_CACHE", tool.as_str()),
        ];
        run_job_env(
            &self.scratch,
            "artifact_download",
            &self.fake.url(),
            &[("pattern", "bundle"), ("path", path)],
            Env {
                process: &process,
                ..Env::default()
            },
        )
    }
}

fn missing(path: &Path) -> bool {
    fs::symlink_metadata(path).is_err()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn download_refuses_destinations_behind_dangling_and_chained_links() -> Result<()> {
    let mut problems = Vec::new();
    let dangling = Seeded::new().await?;
    symlink("missing", dangling.layout.workspace.join("dangling"))?;
    let destination = dangling.layout.workspace.join("dangling/sub");
    let ran = dangling.download(&dangling.layout.home, "dangling/sub")?;
    let declared = Layout::text(&destination);
    problems.extend(
        dangling
            .layout
            .refusal_problems(&ran, "dangling", &declared)?,
    );
    problems.extend(dangling.layout.reason_problems(
        &ran,
        "dangling",
        "is missing behind a link",
    )?);
    problems.extend(dangling.layout.absent_problems("dangling", "dangling/sub"));
    problems.extend(dangling.layout.absent_problems("dangling", "missing"));
    if dangling.layout.outside_listing()? != Layout::untouched() {
        problems.push("dangling: the outside tree changed".to_owned());
    }
    let chained = Seeded::new().await?;
    fs::create_dir_all(chained.layout.workspace.join("a"))?;
    symlink(
        chained.layout.workspace.join("a"),
        chained.layout.workspace.join("abs_in"),
    )?;
    symlink("abs_in/missing", chained.layout.workspace.join("chained"))?;
    let destination = chained.layout.workspace.join("chained/sub");
    let ran = chained.download(&chained.layout.home, "chained/sub")?;
    let declared = Layout::text(&destination);
    problems.extend(
        chained
            .layout
            .refusal_problems(&ran, "chained", &declared)?,
    );
    problems.extend(
        chained
            .layout
            .reason_problems(&ran, "chained", "is missing behind a link")?,
    );
    problems.extend(chained.layout.absent_problems("chained", "chained/sub"));
    problems.extend(chained.layout.absent_problems("chained", "a/missing"));
    if chained.layout.outside_listing()? != Layout::untouched() {
        problems.push("chained: the outside tree changed".to_owned());
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_nested_job_home_is_used_and_a_link_inside_it_cannot_escape() -> Result<()> {
    let mut problems = Vec::new();
    let positive = Seeded::new().await?;
    let home = positive.layout.workspace.join("a/b/home");
    fs::create_dir_all(&home)?;
    let ran = positive.download(&home, "~/ok")?;
    if ran.code != Some(0) {
        problems.push(format!(
            "nested home positive: exit {:?}\n{}",
            ran.code, ran.stdout
        ));
    } else if read_file(home.join("ok/a.txt"))? != b"artifact" {
        problems.push("nested home positive: wrong file bytes".to_owned());
    }
    if positive.layout.outside_listing()? != Layout::untouched() {
        problems.push("nested home positive: the outside tree changed".to_owned());
    }
    let negative = Seeded::new().await?;
    let home = negative.layout.workspace.join("a/b/home");
    fs::create_dir_all(&home)?;
    symlink("../missing", home.join("lnk"))?;
    let destination = home.join("lnk/sub");
    let ran = negative.download(&home, "~/lnk/sub")?;
    let declared = Layout::text(&destination);
    problems.extend(
        negative
            .layout
            .refusal_problems(&ran, "nested link", &declared)?,
    );
    problems.extend(negative.layout.reason_problems(
        &ran,
        "nested link",
        "is missing behind a link",
    )?);
    if !error_lines(&ran.stdout)
        .iter()
        .any(|line| line.contains("a/b/missing"))
    {
        problems.push(format!(
            "nested link: no target suffix a/b/missing\n{}",
            ran.stdout
        ));
    }
    if !missing(&destination) {
        problems.push("nested link: the destination exists".to_owned());
    }
    if !missing(&negative.layout.workspace.join("a/b/missing")) {
        problems.push("nested link: a/b/missing exists".to_owned());
    }
    if negative.layout.outside_listing()? != Layout::untouched() {
        problems.push("nested link: the outside tree changed".to_owned());
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}
