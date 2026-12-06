// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

use super::user::OWNED_ELSEWHERE;
use crate::rust_runner::shape::USER_HOME;

type Check = Result<(), Box<dyn Error>>;

struct Run {
    code: Option<i32>,
    text: String,
}

struct Sandbox {
    dir: TempDir,
}

impl Sandbox {
    fn new() -> Result<Self, Box<dyn Error>> {
        let dir = tempfile::tempdir()?;
        fs::create_dir(dir.path().join("bin"))?;
        Ok(Self { dir })
    }

    fn root(&self) -> &Path {
        self.dir.path()
    }

    fn stub(&self, name: &str, body: &str) -> Check {
        let path = self.root().join("bin").join(name);
        fs::write(&path, format!("#!/bin/sh\n{body}\n"))?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755))?;
        Ok(())
    }

    fn sh(&self, script: &str, args: &[&Path]) -> Result<Run, Box<dyn Error>> {
        let path = format!("{}:/usr/bin:/bin", self.root().join("bin").display());
        let done = Command::new("/bin/sh")
            .args(["-c", script, "sh"])
            .args(args)
            .env("PATH", path)
            .env("STUBS", self.root())
            .output()?;
        Ok(Run {
            code: done.status.code(),
            text: String::from_utf8_lossy(&done.stdout).into_owned(),
        })
    }
}

fn scan(plan: &[&str]) -> Result<(Run, usize), Box<dyn Error>> {
    let sandbox = Sandbox::new()?;
    let calls = sandbox.root().join("calls");
    fs::write(&calls, "")?;
    let outcomes = sandbox.root().join("plan");
    fs::write(&outcomes, plan.join("\n"))?;
    sandbox.stub(
        "find",
        &format!(
            r#"echo x >> '{calls}'; n=$(wc -l < '{calls}' | tr -d ' '); case $(sed -n "${{n}}p" '{plan}') in vanish) echo "find: '/proc/9/x': No such file or directory"; exit 1;; hit) echo /etc/shadow; exit 0;; denied) echo "find: '/x': Permission denied"; exit 1;; broken) exit 1;; esac"#,
            calls = calls.display(),
            plan = outcomes.display()
        ),
    )?;
    let run = sandbox.sh(
        OWNED_ELSEWHERE,
        &[Path::new(USER_HOME), Path::new("500"), Path::new("501")],
    )?;
    let made = fs::read_to_string(&calls)?.lines().count();
    Ok((run, made))
}

#[test]
fn the_owned_files_scan_retries_once_when_an_entry_vanished_and_refuses_after_two() -> Check {
    let (retried, calls) = scan(&["vanish", "clean"])?;
    assert_eq!((retried.code, retried.text.trim(), calls), (Some(0), "", 2));
    let (once, calls) = scan(&["clean"])?;
    assert_eq!((once.code, once.text.trim(), calls), (Some(0), "", 1));
    let (twice, calls) = scan(&["vanish", "vanish", "clean"])?;
    assert_eq!((twice.code, calls), (Some(1), 2));
    let (broken, _) = scan(&["broken", "broken"])?;
    assert_eq!(broken.code, Some(1));
    Ok(())
}

#[test]
fn the_owned_files_scan_reports_a_hit_or_any_other_error_and_never_retries_it() -> Check {
    for outcome in ["hit", "denied"] {
        let (run, calls) = scan(&[outcome, "clean"])?;
        assert!(!run.text.trim().is_empty(), "{outcome}");
        assert_eq!(calls, 1, "{outcome}");
    }
    Ok(())
}

fn scan_real_find(job: (u32, u32), mode: u32) -> Result<String, Box<dyn Error>> {
    let sandbox = Sandbox::new()?;
    let tree = sandbox.root().join("tree");
    fs::create_dir(&tree)?;
    fs::set_permissions(&tree, fs::Permissions::from_mode(mode))?;
    sandbox.stub("find", r#"shift; exec /usr/bin/find "$STUBS/tree" "$@""#)?;
    let (uid, gid) = (job.0.to_string(), job.1.to_string());
    let run = sandbox.sh(
        OWNED_ELSEWHERE,
        &[Path::new(USER_HOME), Path::new(&uid), Path::new(&gid)],
    )?;
    Ok(run.text)
}

#[test]
fn the_owned_files_scan_reports_a_world_writable_dir_the_job_owns_and_prunes_one_it_does_not()
-> Check {
    let me = (
        rustix::process::geteuid().as_raw(),
        rustix::process::getegid().as_raw(),
    );
    let other = (me.0 ^ 0x4000_0000, me.1 ^ 0x4000_0000);
    assert!(
        !scan_real_find(me, 0o777)?.trim().is_empty(),
        "a job-owned world-writable dir"
    );
    assert!(
        scan_real_find(other, 0o777)?.trim().is_empty(),
        "a world-writable dir the job does not own"
    );
    assert!(
        !scan_real_find(me, 0o700)?.trim().is_empty(),
        "a job-owned private dir"
    );
    Ok(())
}
