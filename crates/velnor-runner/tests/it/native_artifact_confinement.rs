// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::os::unix::fs::symlink;

use anyhow::Result;

use super::artifact_support::{Env, JOB_RUN, OLD_JOB, entries_of, read_file, run_job_env, zip_of};
use super::exec_support::{Ran, Scratch};
use super::fake_results::FakeResults;
use super::job_roots_support::Layout;

#[derive(Clone, Copy)]
enum Before {
    Nothing,
    File,
    DirLink,
    FileLink,
    DotDotLink,
    SelfLoop,
}

struct Variant {
    tag: &'static str,
    before: Before,
    path: String,
    declared: String,
    job_home: bool,
    reason: Option<&'static str>,
    absent: Option<&'static str>,
}

fn variant(tag: &'static str, before: Before, path: &str, declared: &str) -> Variant {
    Variant {
        tag,
        before,
        path: path.to_owned(),
        declared: declared.to_owned(),
        job_home: false,
        reason: None,
        absent: None,
    }
}

fn prepare(layout: &Layout, before: Before) -> Result<()> {
    match before {
        Before::Nothing => {}
        Before::File => fs::write(layout.workspace.join("a.txt"), b"a")?,
        Before::DirLink => {
            fs::write(layout.workspace.join("a.txt"), b"a")?;
            layout.link_out("exit-link")?;
        }
        Before::FileLink => {
            fs::write(layout.workspace.join("a.txt"), b"a")?;
            symlink(
                layout.outside.join("marker.txt"),
                layout.workspace.join("secret-link"),
            )?;
        }
        Before::DotDotLink => {
            symlink(&layout.outside, layout.workspace.join("data"))?;
            symlink("data/..", layout.workspace.join("dotdot-link"))?;
        }
        Before::SelfLoop => {
            symlink(layout.workspace.join("loop"), layout.workspace.join("loop"))?;
        }
    }
    Ok(())
}

fn run(
    scratch: &Scratch,
    layout: &Layout,
    fixture: &str,
    url: &str,
    inputs: &[(&str, &str)],
    job_home: bool,
) -> Result<Ran> {
    let process = layout.process();
    let process: Vec<(&str, &str)> = process
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    let outside = Layout::text(&layout.outside);
    let job: Vec<(&str, &str)> = if job_home {
        vec![("HOME", outside.as_str())]
    } else {
        Vec::new()
    };
    run_job_env(
        scratch,
        fixture,
        url,
        inputs,
        Env {
            process: &process,
            job: &job,
            ..Env::default()
        },
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn upload_refuses_a_path_outside_the_job_roots() -> Result<()> {
    let variants = [
        variant(
            "absolute",
            Before::Nothing,
            "{outside}/marker.txt",
            "{outside}/marker.txt",
        ),
        variant(
            "missing outside",
            Before::Nothing,
            "{outside}/missing",
            "{outside}/missing",
        ),
        variant(
            "outside glob",
            Before::Nothing,
            "{outside}/*",
            "{outside}/*",
        ),
        variant(
            "one of two lines",
            Before::File,
            "a.txt\n{outside}/marker.txt",
            "{outside}/marker.txt",
        ),
        variant("directory link", Before::DirLink, "exit-link", "exit-link"),
        variant(
            "missing below link",
            Before::DirLink,
            "exit-link/missing",
            "exit-link/missing",
        ),
        variant("file link", Before::FileLink, "secret-link", "secret-link"),
        variant(
            "directory link met by a glob",
            Before::DirLink,
            "**",
            "exit-link",
        ),
        variant(
            "file link met by a glob",
            Before::FileLink,
            "**",
            "secret-link",
        ),
        Variant {
            job_home: true,
            ..variant("job home", Before::Nothing, "~/marker.txt", "~/marker.txt")
        },
        Variant {
            job_home: true,
            ..variant(
                "missing job home",
                Before::Nothing,
                "~/missing",
                "~/missing",
            )
        },
        Variant {
            reason: Some("Relative pathing '.' and '..' is not allowed."),
            absent: Some("missing"),
            ..variant(
                "escape and return",
                Before::Nothing,
                "missing/../../outside/../{workspace}/new",
                "missing/../../outside/../{workspace}/new",
            )
        },
        Variant {
            reason: Some("too many symbolic links"),
            ..variant("self link", Before::SelfLoop, "loop/x", "loop/x")
        },
    ];
    let mut problems = Vec::new();
    for item in variants {
        let fake = FakeResults::start().await?;
        let scratch = Scratch::new()?;
        let layout = Layout::of(&scratch)?;
        prepare(&layout, item.before)?;
        let path = layout.expanded(&item.path);
        let declared = layout.expanded(&item.declared);
        let ran = run(
            &scratch,
            &layout,
            "artifact_upload",
            &fake.url(),
            &[("name", "bundle"), ("path", &path)],
            item.job_home,
        )?;
        problems.extend(layout.refusal_problems(&ran, item.tag, &declared)?);
        if let Some(reason) = item.reason {
            problems.extend(layout.reason_problems(&ran, item.tag, reason)?);
        }
        if let Some(absent) = item.absent {
            problems.extend(layout.absent_problems(item.tag, absent));
        }
        if !fake.calls("CreateArtifact")?.is_empty() || !fake.artifacts()?.is_empty() {
            problems.push(format!("{}: an artifact was created", item.tag));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn download_refuses_a_destination_outside_the_job_roots() -> Result<()> {
    let variants = [
        variant(
            "absolute",
            Before::Nothing,
            "{outside}/new",
            "{outside}/new",
        ),
        variant("climb", Before::Nothing, "../outside/new", "../outside/new"),
        variant(
            "below a link",
            Before::DirLink,
            "exit-link/new",
            "exit-link/new",
        ),
        variant("a link", Before::DirLink, "exit-link", "exit-link"),
        variant(
            "link with dotdot",
            Before::DotDotLink,
            "dotdot-link/outside/new",
            "dotdot-link/outside/new",
        ),
        variant(
            "dotdot after link",
            Before::DotDotLink,
            "data/../outside/new",
            "data/../outside/new",
        ),
        Variant {
            job_home: true,
            ..variant("job home", Before::Nothing, "~/new", "~/new")
        },
        Variant {
            reason: Some("outside the directories a job may use"),
            absent: Some("missing"),
            ..variant(
                "escape and return",
                Before::Nothing,
                "missing/../../outside/../{workspace}/new",
                "missing/../../outside/../{workspace}/new",
            )
        },
    ];
    let mut problems = Vec::new();
    for item in variants {
        let fake = FakeResults::start().await?;
        fake.seed(
            "bundle",
            JOB_RUN,
            OLD_JOB,
            zip_of(&[("a.txt", b"artifact")])?,
        )?;
        let scratch = Scratch::new()?;
        let layout = Layout::of(&scratch)?;
        prepare(&layout, item.before)?;
        let path = layout.expanded(&item.path);
        let declared = layout.expanded(&item.declared);
        let ran = run(
            &scratch,
            &layout,
            "artifact_download",
            &fake.url(),
            &[("pattern", "bundle"), ("path", &path)],
            item.job_home,
        )?;
        problems.extend(layout.refusal_problems(&ran, item.tag, &declared)?);
        if let Some(reason) = item.reason {
            problems.extend(layout.reason_problems(&ran, item.tag, reason)?);
        }
        if let Some(absent) = item.absent {
            problems.extend(layout.absent_problems(item.tag, absent));
        }
        if !fake.calls("ListArtifacts")?.is_empty() {
            problems.push(format!("{}: ListArtifacts was called", item.tag));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_temp_and_tool_cache_roots_and_a_link_into_them_are_allowed() -> Result<()> {
    let fake = FakeResults::start().await?;
    let scratch = Scratch::new()?;
    let layout = Layout::of(&scratch)?;
    for (dir, name, bytes) in [
        (&layout.temp, "t.txt", b"temp" as &[u8]),
        (&layout.tool, "k.txt", b"tool"),
        (&layout.home, "h.txt", b"home"),
    ] {
        fs::create_dir_all(dir.join("up"))?;
        fs::write(dir.join("up").join(name), bytes)?;
    }
    symlink(layout.temp.join("up"), layout.workspace.join("t"))?;
    let home_link = layout.home.with_file_name("homelink");
    symlink(&layout.home, &home_link)?;
    let temp_up = format!("{}/up", Layout::text(&layout.temp));
    let tool_up = format!("{}/up", Layout::text(&layout.tool));
    let home_text = Layout::text(&home_link);
    let tool_text = Layout::text(&layout.tool);
    let process = [
        ("HOME", home_text.as_str()),
        ("RUNNER_TOOL_CACHE", tool_text.as_str()),
    ];
    let env = Env {
        process: &process,
        ..Env::default()
    };
    let uploads = [
        ("temp", temp_up.as_str(), "t.txt", b"temp" as &[u8]),
        ("tool", tool_up.as_str(), "k.txt", b"tool"),
        ("linked", "t", "t.txt", b"temp"),
        ("home", "~/up", "h.txt", b"home"),
    ];
    for (index, (name, path, entry, bytes)) in uploads.iter().enumerate() {
        let ran = run_job_env(
            &scratch,
            "artifact_upload",
            &fake.url(),
            &[("name", name), ("path", path)],
            env,
        )?;
        assert_eq!(ran.code, Some(0), "{name}: {}", ran.stdout);
        let stored = &fake.artifacts()?[index];
        assert_eq!(stored.name, *name);
        assert_eq!(
            entries_of(&stored.zip)?,
            [((*entry).to_owned(), bytes.to_vec())],
            "{name}"
        );
    }
    let ran = run_job_env(
        &scratch,
        "artifact_download",
        &fake.url(),
        &[
            ("pattern", "temp"),
            ("path", &format!("{}/down", Layout::text(&layout.temp))),
        ],
        env,
    )?;
    assert_eq!(ran.code, Some(0), "{}", ran.stdout);
    assert_eq!(read_file(layout.temp.join("down/t.txt"))?, b"temp");
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn download_through_a_cancelled_parent_does_not_create_the_missing_directory() -> Result<()> {
    let fake = FakeResults::start().await?;
    fake.seed(
        "bundle",
        JOB_RUN,
        OLD_JOB,
        zip_of(&[("a.txt", b"artifact")])?,
    )?;
    let scratch = Scratch::new()?;
    let ran = run_job_env(
        &scratch,
        "artifact_download",
        &fake.url(),
        &[("pattern", "bundle"), ("path", "missing/../data")],
        Env::default(),
    )?;
    assert_eq!(ran.code, Some(0), "{}", ran.stdout);
    assert_eq!(
        read_file(scratch.workspace().join("data/a.txt"))?,
        b"artifact"
    );
    assert!(!scratch.workspace().join("missing").exists());
    Ok(())
}
