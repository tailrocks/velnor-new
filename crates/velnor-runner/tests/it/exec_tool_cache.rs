// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use crate::exec_builder::{bounded, finished, job, run, write_job};
use crate::exec_support::Scratch;

struct Restore(PathBuf);

impl Drop for Restore {
    fn drop(&mut self) {
        let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o755));
    }
}

const VARIABLES: [&str; 3] = [
    "RUNNER_TOOL_CACHE",
    "RUNNER_TOOLSDIRECTORY",
    "AGENT_TOOLSDIRECTORY",
];

fn printed_tool_cache(scratch: &Scratch, environment: &[(&str, &str)]) -> Result<PathBuf> {
    let message = job(vec![run("s", "echo \"cache=$RUNNER_TOOL_CACHE\"")]);
    let path = write_job(scratch, &message)?;
    let launch_dir = scratch.work_dir();
    std::fs::create_dir_all(&launch_dir)?;
    let mut command = bounded(scratch, &path);
    command
        .current_dir(&launch_dir)
        .envs(environment.iter().copied());
    let ran = finished(command)?;
    assert_eq!(ran.code, Some(0), "{}{}", ran.stdout, ran.stderr);
    ran.stdout
        .lines()
        .find_map(|line| line.strip_prefix("cache="))
        .map(PathBuf::from)
        .context("the printed tool cache")
}

#[test]
fn exec_takes_the_first_tool_cache_variable_that_is_set() -> Result<()> {
    for (set, expected) in [
        ([0, 1, 2].as_slice(), 0),
        ([1, 2].as_slice(), 1),
        ([2].as_slice(), 2),
    ] {
        let scratch = Scratch::new()?;
        let directories: Vec<String> = VARIABLES
            .iter()
            .map(|name| scratch.work_dir().join(name).to_string_lossy().into_owned())
            .collect();
        let environment: Vec<(&str, &str)> = set
            .iter()
            .map(|index| (VARIABLES[*index], directories[*index].as_str()))
            .collect();

        let printed = printed_tool_cache(&scratch, &environment)?;

        assert_eq!(printed, Path::new(&directories[expected]), "{set:?}");
    }
    Ok(())
}

#[test]
fn exec_falls_back_to_its_own_tool_cache_when_the_first_variable_is_empty() -> Result<()> {
    let scratch = Scratch::new()?;
    let other = scratch.work_dir().join("other");
    let other = other.to_string_lossy();

    let printed = printed_tool_cache(
        &scratch,
        &[("RUNNER_TOOL_CACHE", ""), ("RUNNER_TOOLSDIRECTORY", &other)],
    )?;

    assert_eq!(printed.file_name(), Some("_tool".as_ref()), "{printed:?}");
    assert_ne!(printed, Path::new(other.as_ref()));
    Ok(())
}

#[test]
fn exec_makes_a_relative_tool_cache_absolute() -> Result<()> {
    let scratch = Scratch::new()?;

    let printed = printed_tool_cache(&scratch, &[("RUNNER_TOOL_CACHE", "relative/cache")])?;

    assert_eq!(
        printed,
        scratch.work_dir().canonicalize()?.join("relative/cache")
    );
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn a_tool_cache_that_is_not_utf8_is_refused_when_the_job_starts() -> Result<()> {
    use std::os::unix::ffi::OsStrExt;

    for name in VARIABLES {
        let scratch = Scratch::new()?;
        let message = job(vec![run("s", "echo \"cache=${{ runner.tool_cache }}\"")]);
        let path = write_job(&scratch, &message)?;
        let directory = scratch
            .work_dir()
            .join(std::ffi::OsStr::from_bytes(b"tc-\xff"));
        std::fs::create_dir_all(&directory)?;
        let mut command = bounded(&scratch, &path);
        command.env(name, &directory);

        let ran = finished(command)?;

        assert_eq!(ran.code, Some(2), "{name}: {}{}", ran.stdout, ran.stderr);
        assert!(
            ran.stderr.contains(&format!("{name} is not valid UTF-8")),
            "{}",
            ran.stderr
        );
        assert!(!ran.stdout.contains("cache="), "{}", ran.stdout);
    }
    Ok(())
}

#[test]
fn an_unopenable_tool_cache_root_fails_the_job_before_the_first_step() -> Result<()> {
    if rustix::process::geteuid().is_root() {
        bail!("the directory permission below does not bind root; run the test as a normal user");
    }
    let scratch = Scratch::new()?;
    let message = job(vec![run("s", "echo cache=$RUNNER_TOOL_CACHE")]);
    let path = write_job(&scratch, &message)?;
    let directory = scratch.work_dir().join("sealed-tool-cache");
    std::fs::create_dir_all(&directory)?;
    let _restore = Restore(directory.clone());
    std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o000))?;
    let mut command = bounded(&scratch, &path);
    command.env("RUNNER_TOOL_CACHE", &directory);
    let ran = finished(command)?;
    assert_ne!(ran.code, Some(0), "{}{}", ran.stdout, ran.stderr);
    assert!(
        ran.stdout
            .contains(&directory.to_string_lossy().to_string()),
        "{}",
        ran.stdout
    );
    assert!(!ran.stdout.contains("job succeeded"), "{}", ran.stdout);
    Ok(())
}
