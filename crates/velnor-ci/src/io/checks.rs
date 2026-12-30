// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::Mutex;

use super::pump::{Capture, pump_counted};
use crate::check_spec::{Check, select};
use crate::cli::ChecksArgs;
use crate::error::CiError;
use crate::escape::inert;

mod environment;
mod git;
mod overrides;

use environment::{environment, refuse_inherited_credentials, resolve, scratch, trusted_path};
use git::Git;

struct Ready {
    check: Check,
    program: PathBuf,
    directory: PathBuf,
}

pub(super) fn run(args: &ChecksArgs) -> Result<String, CiError> {
    refuse_inherited_credentials()?;
    let root = std::env::current_dir()
        .and_then(fs::canonicalize)
        .map_err(|e| CiError::new(format!("cannot read the workspace directory: {e}")))?;
    let path = trusted_path(&root);
    let git = Git {
        program: resolve(&root, &path, "git")?,
        root: &root,
    };
    let base = git.trusted_base(&args.base)?;
    git.refuse_stored_credentials()?;
    let checks = select(&git.read_spec(&base)?, &args.names)?;
    let ready = checks
        .into_iter()
        .map(|check| prepare(&root, &path, check))
        .collect::<Result<Vec<_>, _>>()?;
    let scratch = scratch()?;
    let environment = environment(&root, &path, &scratch.0)?;
    let mut passed = Vec::new();
    let mut failed = Vec::new();
    for one in &ready {
        let checked = overrides::refuse(&root, &one.directory, &one.check.run);
        match checked.and_then(|()| execute(one, &environment)) {
            Ok(()) => passed.push(inert(&one.check.name)),
            Err(why) => failed.push(format!("{}: {why}", inert(&one.check.name))),
        }
    }
    if failed.is_empty() {
        Ok(format!("Passed: {}\n", passed.join(", ")))
    } else {
        Err(CiError::new(format!(
            "failed checks: {}",
            failed.join("; ")
        )))
    }
}

fn prepare(root: &Path, path: &[PathBuf], check: Check) -> Result<Ready, CiError> {
    let program = resolve(root, path, check.run.first().map_or_default(String::as_str))?;
    let directory = fs::canonicalize(root.join(check.dir.as_deref().unwrap_or(".")))
        .ok()
        .filter(|directory| directory.is_dir() && directory.starts_with(root))
        .ok_or_else(|| {
            CiError::new(format!(
                "the dir of check {:?} is not a directory inside the checkout",
                inert(&check.name)
            ))
        })?;
    overrides::refuse(root, &directory, &check.run)?;
    Ok(Ready {
        check,
        program,
        directory,
    })
}

fn execute(ready: &Ready, environment: &[(OsString, OsString)]) -> Result<(), CiError> {
    let check = &ready.check;
    let mut command = Command::new(&ready.program);
    command
        .args(check.run.iter().skip(1))
        .current_dir(&ready.directory)
        .env_clear()
        .envs(environment.iter().map(|(name, value)| (name, value)))
        .envs(
            check
                .env
                .iter()
                .filter_map(|name| Some((name, std::env::var_os(name)?))),
        )
        .stdin(Stdio::null());
    crate::cargo_run::leave_cargo_run(&mut command);
    let fail = |e: io::Error| CiError::new(format!("cannot run it: {e}"));
    let Some(minimum) = check.min_tests else {
        return succeeded(command.status().map_err(fail)?);
    };
    let mut child = command.stderr(Stdio::piped()).spawn().map_err(fail)?;
    let capture = Mutex::new(Capture::default());
    if let Some(stderr) = child.stderr.take() {
        pump_counted(
            stderr,
            io::stderr(),
            &Mutex::new(io::sink()),
            None,
            None,
            &capture,
        );
    }
    succeeded(child.wait().map_err(fail)?)?;
    let run = capture
        .into_inner()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .counts
        .map_or(0, |counts| counts.run);
    if run < minimum.get() {
        return Err(CiError::new(format!(
            "ran {run} tests, fewer than the minimum of {minimum}"
        )));
    }
    Ok(())
}

fn succeeded(status: ExitStatus) -> Result<(), CiError> {
    if status.success() {
        Ok(())
    } else {
        Err(CiError::new(format!("the command ended with {status}")))
    }
}
