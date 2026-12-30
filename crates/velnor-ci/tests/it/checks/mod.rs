// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;
use std::process::{Command, Output};

use crate::io::Repo;

mod alias;
mod tool_homes;
mod trust;

type TestResult = Result<(), Box<dyn Error>>;

const OK: &str = "[[check]]\nname = \"ok\"\nrun = [\"probe\", \"ran-ok\"]\n";

struct Fixture {
    work: Repo,
    tools: Repo,
    base: String,
}

fn script(path: &Path, body: &str) -> TestResult {
    fs::create_dir_all(path.parent().ok_or("parent")?)?;
    fs::write(path, format!("#!/bin/sh\n{body}\n"))?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o755))?;
    Ok(())
}

fn head(work: &Repo) -> Result<String, Box<dyn Error>> {
    let output = Command::new("git")
        .arg("-C")
        .arg(work.root())
        .args(["rev-parse", "HEAD"])
        .output()?;
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}

fn spec(checks: &str) -> String {
    format!("programs = [\"probe\", \"cargo\", \"sh\"]\n{checks}")
}

impl Fixture {
    fn with_spec(name: &str, spec: Option<&str>) -> Result<Self, Box<dyn Error>> {
        let work = Repo::new(name);
        work.write("README.md", "base\n");
        if let Some(spec) = spec {
            work.write(".velnor/checks.toml", spec);
        }
        work.commit();
        let base = head(&work)?;
        work.write("README.md", "change\n");
        work.commit();
        let tools = Repo::empty(&format!("{name}-tools"));
        let log = tools.root().join("log");
        fs::create_dir_all(&log)?;
        fs::create_dir_all(tools.root().join("home"))?;
        fs::create_dir_all(tools.root().join("tmp"))?;
        script(
            &tools.root().join("bin/probe"),
            &format!(
                "printf '%s\\n' \"$@\" >> {log}/args\nenv > {log}/env\nls -A \"$HOME\" > {log}/home-listing\nif [ \"$1\" = fail ]; then exit 3; fi",
                log = log.display()
            ),
        )?;
        Ok(Self { work, tools, base })
    }

    fn new(name: &str, checks: &str) -> Result<Self, Box<dyn Error>> {
        Self::with_spec(name, Some(&spec(checks)))
    }

    fn fake_cargo(&self, stderr: &str, exit: u8) -> TestResult {
        script(
            &self.tools.root().join("bin/cargo"),
            &format!("printf '%s\\n' '{stderr}' >&2\nexit {exit}"),
        )
    }

    fn command(&self, names: &[&str]) -> Command {
        let tools = self.tools.root();
        let mut command = Command::new(env!("CARGO_BIN_EXE_velnor-ci"));
        command
            .current_dir(self.work.root())
            .env_clear()
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", tools.join("bin").display()),
            )
            .env("HOME", tools.join("home"))
            .env("RUNNER_TEMP", tools.join("tmp"))
            .args(["checks", "--base", &self.base])
            .args(names);
        command
    }

    fn run(&self, names: &[&str]) -> Result<Output, Box<dyn Error>> {
        Ok(self.command(names).output()?)
    }

    fn log(&self, name: &str) -> String {
        fs::read_to_string(self.tools.root().join("log").join(name)).unwrap_or_default()
    }
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn refused(fixture: &Fixture, output: &Output, reason: &str) {
    assert!(!output.status.success(), "{reason}: {}", stderr(output));
    assert!(
        stderr(output).contains(reason),
        "{reason}: {}",
        stderr(output)
    );
    assert_eq!(fixture.log("args"), "", "{reason}: a check ran");
}

#[test]
fn checks_pass_the_declared_arguments_verbatim_without_a_shell() -> TestResult {
    let fixture = Fixture::new(
        "checks-argv",
        "[[check]]\nname = \"argv\"\nrun = [\"probe\", \"a b\", \"$(touch injected)\", \";\", \"*\"]\n",
    )?;
    let output = fixture.run(&["argv"])?;
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(fixture.log("args"), "a b\n$(touch injected)\n;\n*\n");
    assert!(!fixture.work.root().join("injected").exists());
    Ok(())
}

#[test]
fn checks_come_from_the_base_commit_not_from_the_change_or_the_worktree() -> TestResult {
    let fixture = Fixture::new("checks-base", OK)?;
    let rewritten = spec("[[check]]\nname = \"ok\"\nrun = [\"probe\", \"from-the-change\"]\n");
    fixture.work.write(".velnor/checks.toml", &rewritten);
    fixture.work.commit();
    fixture.work.write_unstaged(
        ".velnor/checks.toml",
        &spec("[[check]]\nname = \"ok\"\nrun = [\"probe\", \"from-the-worktree\"]\n"),
    );
    let output = fixture.run(&["ok"])?;
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(fixture.log("args"), "ran-ok\n");
    Ok(())
}

#[test]
fn checks_refuse_an_invalid_request_before_anything_runs() -> TestResult {
    let bad = |run: &str| format!("{OK}[[check]]\nname = \"bad\"\n{run}\n");
    let rows: &[(&str, String, &[&str], &str)] = &[
        (
            "unknown-name",
            OK.to_owned(),
            &["ok", "gone"],
            "is not declared",
        ),
        (
            "unlisted",
            bad("run = [\"curl\"]"),
            &["ok"],
            "`programs` does not list",
        ),
        (
            "shell",
            bad("run = [\"sh\", \"-c\", \"x\"]"),
            &["ok"],
            "shell",
        ),
        (
            "path-program",
            bad("run = [\"./probe\"]"),
            &["ok"],
            "without a path",
        ),
        (
            "absolute-dir",
            bad("run = [\"probe\"]\ndir = \"/tmp\""),
            &["ok"],
            "relative path inside",
        ),
        (
            "parent-dir",
            bad("run = [\"probe\"]\ndir = \"a/../..\""),
            &["ok"],
            "relative path inside",
        ),
        (
            "unknown-key",
            bad("run = [\"probe\"]\nshell = true"),
            &["ok"],
            "is invalid",
        ),
        ("duplicate", format!("{OK}{OK}"), &["ok"], "declared twice"),
        (
            "min-tests-without-nextest",
            bad("run = [\"probe\"]\nmin_tests = 1"),
            &["ok"],
            "cargo nextest run",
        ),
        (
            "token-pass-through",
            bad("run = [\"probe\"]\nenv = [\"GITHUB_TOKEN\"]"),
            &["ok"],
            "never gets",
        ),
        (
            "loader-pass-through",
            bad("run = [\"probe\"]\nenv = [\"LD_PRELOAD\"]"),
            &["ok"],
            "never gets",
        ),
        (
            "git-config-pass-through",
            bad("run = [\"probe\"]\nenv = [\"GIT_CONFIG_COUNT\"]"),
            &["ok"],
            "never gets",
        ),
    ];
    for (label, checks, names, reason) in rows {
        let fixture = Fixture::new(&format!("checks-refuse-{label}"), checks)?;
        refused(&fixture, &fixture.run(names)?, reason);
    }
    Ok(())
}

#[test]
fn checks_never_run_a_program_from_the_checkout() -> TestResult {
    let fixture = Fixture::new("checks-planted", OK)?;
    let planted = fixture.work.root().join("bin/probe");
    script(&planted, "echo planted >> planted.log; exit 0")?;
    script(
        &fixture.work.root().join("bin/git"),
        "echo planted-git >> planted.log; exit 1",
    )?;
    let linked = fixture.tools.root().join("linked");
    fs::create_dir_all(&linked)?;
    symlink(&planted, linked.join("probe"))?;
    let tools = fixture.tools.root().join("bin");
    let path = format!(
        "bin:{}:{}:{}:/usr/bin:/bin",
        fixture.work.root().join("bin").display(),
        linked.display(),
        tools.display()
    );
    let output = fixture.command(&["ok"]).env("PATH", &path).output()?;
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(fixture.log("args"), "ran-ok\n");
    assert!(!fixture.work.root().join("planted.log").exists());
    let environment = fixture.log("env");
    let child_path = environment.lines().find(|line| line.starts_with("PATH="));
    let checkout = fixture.work.root().join("bin").display().to_string();
    assert!(
        child_path.is_some_and(|path| !path.contains(&checkout) && !path.contains("=bin:")),
        "{child_path:?}"
    );

    fs::remove_file(tools.join("probe"))?;
    let output = fixture.command(&["ok"]).env("PATH", &path).output()?;
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("no program"),
        "{}",
        stderr(&output)
    );
    assert!(!fixture.work.root().join("planted.log").exists());
    Ok(())
}

#[test]
fn checks_refuse_a_dir_that_leaves_the_checkout_through_a_link() -> TestResult {
    let fixture = Fixture::new(
        "checks-dir-link",
        &format!("{OK}[[check]]\nname = \"out\"\nrun = [\"probe\"]\ndir = \"out\"\n"),
    )?;
    symlink(fixture.tools.root(), fixture.work.root().join("out"))?;
    refused(
        &fixture,
        &fixture.run(&["ok", "out"])?,
        "inside the checkout",
    );
    Ok(())
}

#[test]
fn checks_run_every_named_check_and_fail_when_one_fails() -> TestResult {
    let fixture = Fixture::new(
        "checks-several",
        &format!(
            "[[check]]\nname = \"broken\"\nrun = [\"probe\", \"fail\"]\n{OK}[[check]]\nname = \"inside\"\nrun = [\"probe\", \"inside\"]\ndir = \"sub\"\n"
        ),
    )?;
    fs::create_dir_all(fixture.work.root().join("sub"))?;
    let output = fixture.run(&["broken", "ok", "inside"])?;
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("failed checks: broken"),
        "{}",
        stderr(&output)
    );
    assert_eq!(fixture.log("args"), "fail\nran-ok\ninside\n");
    Ok(())
}

#[test]
fn checks_hold_a_test_run_to_its_minimum_count() -> TestResult {
    let checks =
        "[[check]]\nname = \"tests\"\nrun = [\"cargo\", \"nextest\", \"run\"]\nmin_tests = 3\n";
    let rows: &[(&str, &str, u8, Option<&str>)] = &[
        (
            "enough",
            "     Summary [   0.123s] 3 tests run: 3 passed, 0 skipped",
            0,
            None,
        ),
        (
            "below",
            "     Summary [   0.123s] 2 tests run: 2 passed, 0 skipped",
            0,
            Some("ran 2 tests, fewer than the minimum of 3"),
        ),
        (
            "partial",
            "     Summary [   0.123s] 2/4 tests run: 2 passed, 0 skipped",
            0,
            Some("ran 2 tests"),
        ),
        (
            "one",
            "     Summary [   0.123s] 1 test run: 1 passed, 0 skipped",
            0,
            Some("ran 1 tests"),
        ),
        ("silent", "Finished", 0, Some("ran 0 tests")),
        (
            "failed",
            "     Summary [   0.123s] 9 tests run: 8 passed, 1 failed, 0 skipped",
            100,
            Some("the command ended with"),
        ),
    ];
    for (label, output_line, exit, reason) in rows {
        let fixture = Fixture::new(&format!("checks-min-{label}"), checks)?;
        fixture.fake_cargo(output_line, *exit)?;
        let output = fixture.run(&["tests"])?;
        match reason {
            None => assert!(output.status.success(), "{label}: {}", stderr(&output)),
            Some(reason) => {
                assert!(!output.status.success(), "{label}");
                assert!(
                    stderr(&output).contains(reason),
                    "{label}: {}",
                    stderr(&output)
                );
            }
        }
    }
    Ok(())
}

#[test]
fn checks_give_a_command_neither_the_parent_environment_nor_its_home() -> TestResult {
    let fixture = Fixture::new(
        "checks-isolation",
        "[[check]]\nname = \"env\"\nrun = [\"probe\"]\nenv = [\"DATABASE_URL\"]\n",
    )?;
    let home = fixture.tools.root().join("home");
    fs::write(home.join(".netrc"), "machine github.com password x")?;
    let output = fixture
        .command(&["env"])
        .env("PUBLISH_CONTEXT", "not-for-checks")
        .env("SSH_AUTH_SOCK", "/nonexistent/agent")
        .env("DATABASE_URL", "postgres://fixture")
        .output()?;
    assert!(output.status.success(), "{}", stderr(&output));
    let environment = fixture.log("env");
    for absent in ["PUBLISH_CONTEXT", "SSH_AUTH_SOCK", "RUNNER_TEMP="] {
        assert!(!environment.contains(absent), "{absent}\n{environment}");
    }
    assert!(environment.contains("DATABASE_URL=postgres://fixture"));
    assert!(!environment.contains(&format!("HOME={}\n", home.display())));
    assert_eq!(fixture.log("home-listing"), "");
    assert_eq!(fs::read_dir(fixture.tools.root().join("tmp"))?.count(), 0);
    Ok(())
}
