// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use velnor_runner::exec::{
    AdapterRegistry, AnnotationLevel, JobCancel, JobResult, RunOptions, StepResult, run_job,
};

use super::artifact_support::{Env, JOB_RUN, OLD_JOB, entries_of, read_file, run_job_env, zip_of};
use super::exec_builder::{Recorder, execute, expression, job, mapping, parse, run};
use super::exec_support::{Ran, Scratch};
use super::fake_results::FakeResults;
use super::job_roots_support::{Layout, SENTINEL};

fn stray_control_entries(parent: &Path) -> Result<Vec<String>> {
    let entries = fs::read_dir(parent).with_context(|| format!("read {}", parent.display()))?;
    let mut stray = Vec::new();
    for entry in entries {
        let name = entry?.file_name().to_string_lossy().into_owned();
        if name.starts_with(".velnor-command-") || name.starts_with(".purge-") {
            stray.push(name);
        }
    }
    stray.sort();
    Ok(stray)
}

struct Writable(PathBuf);

impl Drop for Writable {
    fn drop(&mut self) {
        let _ = fs::set_permissions(&self.0, fs::Permissions::from_mode(0o755));
    }
}

fn run_swapped(
    scratch: &Scratch,
    layout: &Layout,
    fixture: &str,
    url: &str,
    inputs: &[(&str, &str)],
) -> Result<(Ran, Writable)> {
    fs::set_permissions(&layout.outside, fs::Permissions::from_mode(0o555))?;
    let guard = Writable(layout.outside.clone());
    let script = format!(
        "mv \"$RUNNER_TEMP\" \"$RUNNER_TEMP.moved\"\nln -s '{}' \"$RUNNER_TEMP\"",
        Layout::text(&layout.outside)
    );
    let owned = layout.process();
    let process: Vec<(&str, &str)> = owned
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    let ran = run_job_env(
        scratch,
        fixture,
        url,
        inputs,
        Env {
            process: &process,
            script_before: Some(&script),
            ..Env::default()
        },
    )?;
    Ok((ran, guard))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn upload_after_a_step_replaces_the_temp_directory_succeeds() -> Result<()> {
    let fake = FakeResults::start().await?;
    let scratch = Scratch::new()?;
    let layout = Layout::of(&scratch)?;
    fs::write(layout.workspace.join("out.txt"), b"artifact")?;
    let (ran, _guard) = run_swapped(
        &scratch,
        &layout,
        "artifact_upload",
        &fake.url(),
        &[("name", "bundle"), ("path", "out.txt")],
    )?;
    assert_eq!(ran.code, Some(0), "{}", ran.stdout);
    let stored = fake.artifacts()?;
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].name, "bundle");
    assert_eq!(
        entries_of(&stored[0].zip)?,
        [("out.txt".to_owned(), b"artifact".to_vec())]
    );
    assert_eq!(layout.outside_listing()?, Layout::untouched());
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn download_after_a_step_replaces_the_temp_directory_succeeds() -> Result<()> {
    let fake = FakeResults::start().await?;
    fake.seed(
        "bundle",
        JOB_RUN,
        OLD_JOB,
        zip_of(&[("a.txt", b"artifact")])?,
    )?;
    let scratch = Scratch::new()?;
    let layout = Layout::of(&scratch)?;
    let (ran, _guard) = run_swapped(
        &scratch,
        &layout,
        "artifact_download",
        &fake.url(),
        &[("pattern", "bundle"), ("path", "restored")],
    )?;
    assert_eq!(ran.code, Some(0), "{}", ran.stdout);
    assert_eq!(
        read_file(layout.workspace.join("restored/a.txt"))?,
        b"artifact"
    );
    assert_eq!(layout.outside_listing()?, Layout::untouched());
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_script_step_runs_after_a_previous_step_replaces_the_temp_directory() -> Result<()> {
    let scratch = Scratch::new()?;
    let layout = Layout::of(&scratch)?;
    let canonical_parent = fs::canonicalize(&layout.temp)?
        .parent()
        .context("the canonical temp parent")?
        .to_path_buf();
    let commands = layout.outside.join("_runner_file_commands");
    fs::create_dir_all(&commands)?;
    fs::write(commands.join("sentinel.txt"), b"sentinel")?;
    let swap = format!(
        "mv \"$RUNNER_TEMP\" \"$RUNNER_TEMP.moved\"\nln -s '{}' \"$RUNNER_TEMP\"",
        Layout::text(&layout.outside)
    );
    let put = "echo FOO=bar >> \"$GITHUB_ENV\"\necho out=value >> \"$GITHUB_OUTPUT\"\necho /opt/added >> \"$GITHUB_PATH\"\necho summary-text >> \"$GITHUB_STEP_SUMMARY\"";
    let show = "echo \"foo=$FOO\"\necho \"path=$PATH\"\ncase \"$GITHUB_EVENT_PATH\" in \"$RUNNER_TEMP\"/*) exit 9;; */.velnor-command-*/*) ;; *) exit 8;; esac\ncat \"$GITHUB_EVENT_PATH\" > /dev/null\necho event-ok";
    let mut message = job(vec![run("swap", &swap), run("put", put), run("show", show)]);
    message["JobOutputs"] = mapping(&[("out", expression("steps.put.outputs.out"))]);
    let (finished, lines) = execute(
        &message,
        &scratch,
        &AdapterRegistry::empty(),
        JobCancel::new(),
    )
    .await?;
    assert_eq!(finished.result, JobResult::Succeeded);
    assert_eq!(finished.steps.len(), 3);
    for step in &finished.steps {
        assert_eq!(step.outcome, StepResult::Succeeded, "{}", lines.join("\n"));
        assert_eq!(step.conclusion, StepResult::Succeeded);
    }
    assert_eq!(
        finished.outputs.get("out").map(String::as_str),
        Some("value")
    );
    assert_eq!(
        finished.steps[1].summary.as_deref(),
        Some(b"summary-text\n".as_slice())
    );
    let summary_path = finished.steps[1]
        .summary_path
        .clone()
        .context("the step summary path")?;
    assert_eq!(fs::read(&summary_path)?, b"summary-text\n");
    let expected_name = format!("{}.md", finished.steps[1].number);
    assert_eq!(
        summary_path.file_name().and_then(|name| name.to_str()),
        Some(expected_name.as_str()),
        "{}",
        summary_path.display()
    );
    let summary_dir = summary_path.parent().context("the summary directory")?;
    assert_eq!(
        summary_dir.file_name().and_then(|name| name.to_str()),
        Some("step_summary"),
        "{}",
        summary_dir.display()
    );
    let control = summary_dir.parent().context("the control directory")?;
    assert_eq!(control.parent(), Some(canonical_parent.as_path()));
    assert!(
        control
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with(".velnor-command-")),
        "{}",
        control.display()
    );
    let control_path = control.to_path_buf();
    assert!(lines.iter().any(|line| line == "foo=bar"), "{lines:?}");
    assert!(lines.iter().any(|line| line == "event-ok"), "{lines:?}");
    let path = lines
        .iter()
        .find_map(|line| line.strip_prefix("path="))
        .context("the path line")?;
    assert!(path.split(':').any(|entry| entry == "/opt/added"), "{path}");
    let expected = vec![
        ("_runner_file_commands/".to_owned(), Vec::new()),
        (
            "_runner_file_commands/sentinel.txt".to_owned(),
            b"sentinel".to_vec(),
        ),
        ("marker.txt".to_owned(), SENTINEL.to_vec()),
    ];
    assert_eq!(layout.outside_listing()?, expected);
    drop(finished);
    assert!(
        fs::symlink_metadata(&control_path).is_err(),
        "{} survived",
        control_path.display()
    );
    assert_eq!(
        stray_control_entries(&canonical_parent)?,
        Vec::<String>::new()
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_descendant_that_closes_inherited_descriptors_writes_the_command_files() -> Result<()> {
    let scratch = Scratch::new()?;
    let write = r#"python3 - <<'PY'
import os, subprocess
code = """import os
values = {
    'GITHUB_ENV': 'FOO=bar\\n',
    'GITHUB_OUTPUT': 'out=value\\n',
    'GITHUB_PATH': '/opt/closed\\n',
    'GITHUB_STEP_SUMMARY': 'closed-summary\\n',
}
for name, text in values.items():
    with open(os.environ[name], 'a') as handle:
        handle.write(text)
"""
subprocess.run(['python3', '-c', code], check=True, close_fds=True)
PY
"#;
    let show = "echo \"foo=$FOO\"\necho \"path=$PATH\"";
    let mut message = job(vec![run("write", write), run("show", show)]);
    message["JobOutputs"] = mapping(&[("out", expression("steps.write.outputs.out"))]);
    let (finished, lines) = execute(
        &message,
        &scratch,
        &AdapterRegistry::empty(),
        JobCancel::new(),
    )
    .await?;
    assert_eq!(
        finished.result,
        JobResult::Succeeded,
        "{}",
        lines.join("\n")
    );
    assert_eq!(
        finished.outputs.get("out").map(String::as_str),
        Some("value")
    );
    assert_eq!(
        finished.steps[0].summary.as_deref(),
        Some(b"closed-summary\n".as_slice())
    );
    assert!(lines.iter().any(|line| line == "foo=bar"), "{lines:?}");
    let path = lines
        .iter()
        .find_map(|line| line.strip_prefix("path="))
        .context("the path line")?;
    assert!(
        path.split(':').any(|entry| entry == "/opt/closed"),
        "{path}"
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_read_only_temp_parent_fails_before_any_step() -> Result<()> {
    if rustix::process::geteuid().is_root() {
        bail!("the directory permission below does not bind root; run the test as a normal user");
    }
    let scratch = Scratch::new()?;
    let locked_parent = scratch.workspace().with_file_name("locked");
    fs::create_dir_all(&locked_parent)?;
    let locked_parent = fs::canonicalize(&locked_parent)?;
    let locked_temp = locked_parent.join("temp");
    fs::create_dir_all(&locked_temp)?;
    fs::create_dir_all(scratch.workspace())?;
    fs::create_dir_all(scratch.options().tool_cache)?;
    fs::set_permissions(&locked_parent, fs::Permissions::from_mode(0o555))?;
    let _restore = Writable(locked_parent.clone());
    let options = RunOptions {
        temp: locked_temp,
        ..scratch.options()
    };
    let message = parse(&job(vec![run("s", "echo ran")]))?;
    let mut recorder = Recorder::default();
    let finished = run_job(
        &message,
        &options,
        &AdapterRegistry::empty(),
        &mut recorder,
        JobCancel::new(),
    )
    .await;
    assert_eq!(finished.result, JobResult::Failed);
    assert!(finished.steps.is_empty());
    let annotation = finished
        .annotations
        .iter()
        .find(|annotation| annotation.level == AnnotationLevel::Error)
        .context("the error annotation")?;
    let parent_text = locked_parent.display().to_string();
    assert!(
        annotation.message.contains("the runner temp parent"),
        "{}",
        annotation.message
    );
    assert!(
        annotation.message.contains(&parent_text),
        "{}",
        annotation.message
    );
    assert!(
        annotation
            .message
            .contains("must allow a new private job control directory"),
        "{}",
        annotation.message
    );
    let mut leftover = Vec::new();
    for entry in fs::read_dir(&locked_parent)? {
        let name = entry?.file_name().to_string_lossy().into_owned();
        if name.starts_with(".velnor-command-") {
            leftover.push(name);
        }
    }
    assert!(leftover.is_empty(), "{leftover:?}");
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_unreadable_control_directory_is_removed_when_the_job_finishes() -> Result<()> {
    if rustix::process::geteuid().is_root() {
        bail!("the directory permission below does not bind root; run the test as a normal user");
    }
    let scratch = Scratch::new()?;
    let layout = Layout::of(&scratch)?;
    let canonical_parent = fs::canonicalize(&layout.temp)?
        .parent()
        .context("the canonical temp parent")?
        .to_path_buf();
    let script = "control=$(dirname \"$(dirname \"$GITHUB_ENV\")\")\nprintf '%s' \"$control\" > \"$GITHUB_WORKSPACE/control-path\"\nchmod 000 \"$control\"";
    let message = job(vec![run("seal", script)]);
    let (finished, _lines) = execute(
        &message,
        &scratch,
        &AdapterRegistry::empty(),
        JobCancel::new(),
    )
    .await?;
    let control = PathBuf::from(
        fs::read_to_string(layout.workspace.join("control-path"))
            .context("read the control path")?,
    );
    assert_eq!(control.parent(), Some(canonical_parent.as_path()));
    assert!(
        control
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with(".velnor-command-")),
        "{}",
        control.display()
    );
    drop(finished);
    assert!(
        fs::symlink_metadata(&control).is_err(),
        "{} survived",
        control.display()
    );
    assert_eq!(
        stray_control_entries(&canonical_parent)?,
        Vec::<String>::new()
    );
    Ok(())
}
