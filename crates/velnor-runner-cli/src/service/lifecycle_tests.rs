// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::cell::RefCell;
use std::io::{Read, Write};
use std::os::fd::OwnedFd;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use super::{Environment, Location, start_with, stop_with, write_plist};

struct Installed {
    location: Location,
    state: PathBuf,
    logs: PathBuf,
    orb: PathBuf,
}

fn install(root: &Path) -> std::io::Result<Installed> {
    let bin = root.join("bin");
    std::fs::create_dir_all(&bin)?;
    let tool = |name: &str| -> std::io::Result<PathBuf> {
        let path = bin.join(name);
        std::fs::write(&path, "#!/bin/sh\n")?;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))?;
        Ok(path)
    };
    let environment = Environment {
        orb: tool("orb")?,
        runner_binary: tool("velnor-runner")?,
    };
    let location = Location {
        uid: rustix::process::geteuid().as_raw(),
        binary: root.join("velnor-host"),
        plist: root.join("LaunchAgents").join("host.plist"),
    };
    let (state, logs) = (root.join("state"), root.join("logs"));
    assert!(write_plist(
        &location.binary,
        &environment,
        &state,
        &location.plist,
        &logs
    ));
    Ok(Installed {
        orb: environment.orb,
        location,
        state,
        logs,
    })
}

fn code(exit: ExitCode) -> String {
    format!("{exit:?}")
}

fn failure() -> String {
    code(ExitCode::from(1))
}

struct RestoreStderr(OwnedFd);

impl Drop for RestoreStderr {
    fn drop(&mut self) {
        let _ = rustix::stdio::dup2_stderr(&self.0);
    }
}

fn with_stderr(run: impl FnOnce() -> ExitCode) -> std::io::Result<(ExitCode, String)> {
    let _ = std::io::stderr().flush();
    let (reader, writer) = rustix::pipe::pipe()?;
    let saved = rustix::io::dup(rustix::stdio::stderr())?;
    rustix::stdio::dup2_stderr(&writer)?;
    drop(writer);
    let restore = RestoreStderr(saved);
    let exit = run();
    let _ = std::io::stderr().flush();
    drop(restore);
    let mut text = String::new();
    std::fs::File::from(reader).read_to_string(&mut text)?;
    Ok((exit, text))
}

#[test]
fn start_enables_then_bootstraps_and_stop_boots_out_a_trusted_service() -> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    let installed = install(&temp.path().canonicalize()?)?;
    let start_calls = RefCell::new(Vec::new());
    let stop_calls = RefCell::new(Vec::new());
    let start_record = |argv: &[String]| {
        start_calls.borrow_mut().push(argv.join(" "));
        Some(0)
    };
    let stop_record = |argv: &[String]| {
        stop_calls.borrow_mut().push(argv.join(" "));
        ExitCode::SUCCESS
    };
    let (state, logs) = (&installed.state, &installed.logs);
    let loaded = |uid| {
        assert_eq!(uid, installed.location.uid);
        false
    };
    assert_eq!(
        code(start_with(
            &installed.location,
            state,
            logs,
            loaded,
            start_record,
        )),
        code(ExitCode::SUCCESS)
    );
    assert_eq!(
        code(stop_with(&installed.location, state, logs, stop_record)),
        code(ExitCode::SUCCESS)
    );
    let uid = installed.location.uid;
    assert_eq!(
        start_calls.into_inner(),
        vec![
            format!("/bin/launchctl enable gui/{uid}/com.tailrocks.velnor.host"),
            format!(
                "/bin/launchctl bootstrap gui/{uid} {}",
                installed.location.plist.display()
            ),
        ]
    );
    assert_eq!(
        stop_calls.into_inner(),
        vec![format!(
            "/bin/launchctl bootout gui/{uid}/com.tailrocks.velnor.host"
        )]
    );
    Ok(())
}

#[test]
fn start_refuses_an_already_loaded_service_before_enabling_or_bootstrapping() -> std::io::Result<()>
{
    let temp = tempfile::tempdir()?;
    let installed = install(&temp.path().canonicalize()?)?;
    let calls = RefCell::new(Vec::new());
    let record = |argv: &[String]| {
        calls.borrow_mut().push(argv.join(" "));
        Some(0)
    };
    let loaded = |uid| {
        assert_eq!(uid, installed.location.uid);
        true
    };
    let (exit, stderr) = with_stderr(|| {
        start_with(
            &installed.location,
            &installed.state,
            &installed.logs,
            loaded,
            record,
        )
    })?;
    assert_eq!(code(exit), failure());
    assert_eq!(
        stderr,
        "com.tailrocks.velnor.host is already loaded in launchd. Run `velnor-host service stop`, then `velnor-host service start`.\n"
    );
    assert_eq!(calls.into_inner(), Vec::<String>::new());
    Ok(())
}

#[test]
fn start_does_not_bootstrap_when_enable_fails() -> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    let installed = install(&temp.path().canonicalize()?)?;
    let calls = RefCell::new(Vec::new());
    let record = |argv: &[String]| {
        calls.borrow_mut().push(argv.join(" "));
        Some(1)
    };
    let uid = installed.location.uid;
    let (exit, stderr) = with_stderr(|| {
        start_with(
            &installed.location,
            &installed.state,
            &installed.logs,
            |_| false,
            record,
        )
    })?;
    assert_eq!(code(exit), failure());
    assert_eq!(
        stderr,
        format!("launchctl could not enable com.tailrocks.velnor.host in gui/{uid}.\n")
    );
    assert_eq!(
        calls.into_inner(),
        vec![format!(
            "/bin/launchctl enable gui/{uid}/com.tailrocks.velnor.host"
        )]
    );
    Ok(())
}

#[test]
fn start_fails_when_bootstrap_fails() -> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    let installed = install(&temp.path().canonicalize()?)?;
    let calls = RefCell::new(Vec::new());
    let record = |argv: &[String]| {
        calls.borrow_mut().push(argv.join(" "));
        if argv.get(1).map(String::as_str) == Some("bootstrap") {
            Some(5)
        } else {
            Some(0)
        }
    };
    assert_eq!(
        code(start_with(
            &installed.location,
            &installed.state,
            &installed.logs,
            |_| false,
            record,
        )),
        failure()
    );
    let uid = installed.location.uid;
    assert_eq!(
        calls.into_inner(),
        vec![
            format!("/bin/launchctl enable gui/{uid}/com.tailrocks.velnor.host"),
            format!(
                "/bin/launchctl bootstrap gui/{uid} {}",
                installed.location.plist.display()
            ),
        ]
    );
    Ok(())
}

#[test]
fn start_and_stop_refuse_before_launchctl_when_the_recorded_orb_became_writable()
-> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    let installed = install(&temp.path().canonicalize()?)?;
    std::fs::set_permissions(&installed.orb, std::fs::Permissions::from_mode(0o775))?;
    let loaded_calls = RefCell::new(0_u32);
    let start_calls = RefCell::new(Vec::new());
    let stop_calls = RefCell::new(Vec::new());
    let loaded = |_: u32| {
        *loaded_calls.borrow_mut() += 1;
        false
    };
    let start_record = |argv: &[String]| {
        start_calls.borrow_mut().push(argv.join(" "));
        Some(0)
    };
    let stop_record = |argv: &[String]| {
        stop_calls.borrow_mut().push(argv.join(" "));
        ExitCode::SUCCESS
    };
    let (state, logs) = (&installed.state, &installed.logs);
    assert_eq!(
        code(start_with(
            &installed.location,
            state,
            logs,
            loaded,
            start_record,
        )),
        failure()
    );
    assert_eq!(
        code(stop_with(&installed.location, state, logs, stop_record)),
        failure()
    );
    assert_eq!(*loaded_calls.borrow(), 0);
    assert_eq!(start_calls.into_inner(), Vec::<String>::new());
    assert_eq!(stop_calls.into_inner(), Vec::<String>::new());
    Ok(())
}
