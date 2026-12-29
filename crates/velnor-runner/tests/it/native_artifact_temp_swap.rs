// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use anyhow::{Context, Result};
use velnor_runner::exec::{AdapterRegistry, JobCancel, JobResult, StepResult};

use super::artifact_support::{Env, JOB_RUN, OLD_JOB, entries_of, read_file, run_job_env, zip_of};
use super::exec_builder::{execute, expression, job, mapping, run};
use super::exec_support::{Ran, Scratch};
use super::fake_results::FakeResults;
use super::job_roots_support::{Layout, SENTINEL};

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
    let commands = layout.outside.join("_runner_file_commands");
    fs::create_dir_all(&commands)?;
    fs::write(commands.join("sentinel.txt"), b"sentinel")?;
    let swap = format!(
        "mv \"$RUNNER_TEMP\" \"$RUNNER_TEMP.moved\"\nln -s '{}' \"$RUNNER_TEMP\"",
        Layout::text(&layout.outside)
    );
    let put = "echo FOO=bar >> \"$GITHUB_ENV\"\necho out=value >> \"$GITHUB_OUTPUT\"\necho /opt/added >> \"$GITHUB_PATH\"\necho summary-text >> \"$GITHUB_STEP_SUMMARY\"";
    let show = "echo \"foo=$FOO\"\necho \"path=$PATH\"";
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
    assert!(finished.steps[1].summary_path.is_some());
    assert!(lines.iter().any(|line| line == "foo=bar"), "{lines:?}");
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
