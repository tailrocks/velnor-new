// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::fs::{self, File};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use crate::generated_check::{CHECK, job, rendered};
use crate::setup_action::{Install, TestResult, program};

const CURL: &str = r#"#!/bin/sh
dir=$(dirname "$0")
retries=
out=
status_wanted=
previous=
for argument; do
  case "$previous" in
    --retry) [ "$argument" = 0 ] || retries=1 ;;
    --output) out=$argument ;;
    --write-out) status_wanted=1 ;;
  esac
  previous=$argument
done
echo "$previous" >> "$dir/calls"
call=$(wc -l < "$dir/calls")
outcome=$(sed -n "$((call))p" "$dir/plan")
[ -n "$outcome" ] || outcome=$(tail -n 1 "$dir/plan")
status=200
code=0
case "$outcome" in
  ok) cp "$dir/payload" "$out" ;;
  cut) printf partial > "$out"; code=18 ;;
  big) code=63 ;;
  refused) status=000; code=7 ;;
  *) status=$outcome; code=22 ;;
esac
[ -z "$status_wanted" ] || printf '%s' "$status"
case "$retries-$outcome" in 1-404 | 1-cut | 1-big) exit 0 ;; esac
exit "$code"
"#;

const SLEEP: &str = r#"#!/bin/sh
case "$1" in *.*) exec /bin/sleep "$1" ;; esac
echo "$1" >> "$(dirname "$0")/waits"
"#;

const UNAME_LINUX_X64: &str = r#"#!/bin/sh
case "$1" in -m) echo x86_64 ;; *) echo Linux ;; esac
"#;

const DATE_500_SECONDS_PER_CALL: &str = r#"#!/bin/sh
dir=$(dirname "$0")
echo >> "$dir/ticks"
echo "$(($(wc -l < "$dir/ticks") * 500))"
"#;

struct Ran {
    install: Install,
    success: bool,
    output: String,
    calls: usize,
    waits: Vec<u64>,
}

fn executable(path: &Path, body: &str) -> Result<(), std::io::Error> {
    fs::write(path, body)?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o755))
}

fn shims(install: &Install, plan: &[&str]) -> Result<PathBuf, Box<dyn Error>> {
    let shims = install.work.join("shims");
    fs::create_dir_all(&shims)?;
    executable(&shims.join("curl"), CURL)?;
    executable(&shims.join("sleep"), SLEEP)?;
    fs::write(shims.join("plan"), plan.join("\n") + "\n")?;
    Ok(shims)
}

fn observed(
    install: Install,
    shims: &Path,
    success: bool,
    output: &Path,
) -> Result<Ran, Box<dyn Error>> {
    let calls = fs::read_to_string(shims.join("calls"))?.lines().count();
    let waits = fs::read_to_string(shims.join("waits"))
        .unwrap_or_default()
        .lines()
        .map(str::parse::<u64>)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Ran {
        success,
        output: fs::read_to_string(output)?,
        calls,
        waits,
        install,
    })
}

fn action(name: &str, plan: &[&str], date: Option<&str>) -> Result<Ran, Box<dyn Error>> {
    let install = Install::new(name)?;
    let shims = shims(&install, plan)?;
    fs::copy(install.archive_path(), shims.join("payload"))?;
    if let Some(body) = date {
        executable(&shims.join("date"), body)?;
    }
    let output = install.work.join("output");
    let stdout = File::create(&output)?;
    let path = format!("{}:/usr/bin:/bin", shims.display());
    let status = install
        .spawn(None, |command| {
            command.env("PATH", path).stdout(stdout);
        })?
        .wait_within(Duration::from_secs(30))?
        .ok_or("the install script did not finish in 30 seconds")?;
    observed(install, &shims, status.success(), &output)
}

fn generator(name: &str, plan: &[&str], digest: Option<&str>) -> Result<Ran, Box<dyn Error>> {
    let workflow = job(&rendered(CHECK)?)?;
    let script = workflow["steps"]
        .as_array()
        .and_then(|steps| {
            steps
                .iter()
                .find_map(|step| step["env"]["VELNOR_GEN_INSTALL"].as_str())
        })
        .ok_or("no velnor-gen install script")?;
    let install = Install::new(name)?;
    let shims = shims(&install, plan)?;
    let packed = install.work.join("generator");
    fs::create_dir_all(&packed)?;
    fs::write(packed.join("velnor-gen"), b"#!/bin/sh\n")?;
    let packed_archive = shims.join("payload");
    let tar = Command::new(program("tar"))
        .arg("-czf")
        .arg(&packed_archive)
        .arg("-C")
        .arg(&packed)
        .arg("velnor-gen")
        .status()?;
    if !tar.success() {
        return Err("tar could not pack the fixture generator".into());
    }
    let actual = Command::new(program("shasum"))
        .args(["-a", "256"])
        .arg(&packed_archive)
        .output()?
        .stdout;
    let actual = String::from_utf8(actual)?;
    let actual = actual.split_whitespace().next().ok_or("no digest")?;
    let path_file = install.work.join("generator-path");
    File::create(&path_file)?;
    let run = Command::new(program("bash"))
        .args(["-c", "eval \"$VELNOR_GEN_INSTALL\""])
        .env("VELNOR_GEN_INSTALL", script)
        .env("VELNOR_GEN_ARCHIVE", "velnor-gen.tar.gz")
        .env("VELNOR_GEN_SHA256", digest.unwrap_or(actual))
        .env("VELNOR_GEN_RELEASE", "https://releases.invalid")
        .env("RUNNER_OS", "Linux")
        .env("RUNNER_ARCH", "X64")
        .env("RUNNER_TEMP", install.work.join("temp"))
        .env("GITHUB_RUN_ID", "1")
        .env("GITHUB_RUN_ATTEMPT", "1")
        .env("GITHUB_PATH", &path_file)
        .env("PATH", format!("{}:/usr/bin:/bin", shims.display()))
        .output()?;
    let output = install.work.join("output");
    fs::write(&output, &run.stdout)?;
    observed(install, &shims, run.status.success(), &output)
}

fn scanners(name: &str, plan: &[&str]) -> Result<Ran, Box<dyn Error>> {
    let install = Install::new(name)?;
    let shims = shims(&install, plan)?;
    executable(&shims.join("uname"), UNAME_LINUX_X64)?;
    fs::write(shims.join("payload"), b"not the pinned release\n")?;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let destination = install.work.join("scanners");
    let run = Command::new(program("bash"))
        .arg(root.join("scripts/install-secret-scanners.sh"))
        .arg(&destination)
        .env("PATH", format!("{}:/usr/bin:/bin:/sbin", shims.display()))
        .env_remove("GITHUB_PATH")
        .output()?;
    let output = install.work.join("output");
    fs::write(&output, &run.stderr)?;
    observed(install, &shims, run.status.success(), &output)
}

fn installed_scanners(ran: &Ran) -> Result<usize, std::io::Error> {
    Ok(fs::read_dir(ran.install.work.join("scanners/bin"))?.count())
}

fn generator_path(ran: &Ran) -> Result<String, std::io::Error> {
    fs::read_to_string(ran.install.work.join("generator-path"))
}

#[test]
fn the_action_installs_the_whole_archive_after_a_cut_off_download() -> TestResult {
    let ran = action("retry-cut", &["cut", "ok"], None)?;
    assert!(ran.success, "{}", ran.output);
    assert_eq!(ran.install.installed()?, ran.install.binary);
    assert_eq!((ran.calls, ran.waits), (2, vec![1]));
    Ok(())
}

#[test]
fn the_action_retries_a_refused_connection_and_a_rate_limit() -> TestResult {
    let ran = action("retry-transient", &["refused", "429", "ok"], None)?;
    assert!(ran.success, "{}", ran.output);
    assert_eq!(ran.install.installed()?, ran.install.binary);
    assert_eq!((ran.calls, ran.waits), (3, vec![1, 2]));
    Ok(())
}

#[test]
fn the_action_tries_a_server_error_four_times_per_tag_and_then_reports_it() -> TestResult {
    let ran = action("retry-502", &["502"], None)?;
    assert!(!ran.success);
    assert_eq!((ran.calls, ran.waits), (8, vec![1, 2, 4, 1, 2, 4]));
    assert!(
        ran.output
            .contains("curl exit 22, last HTTP status 502; rust-ci-v1.2.3"),
        "{}",
        ran.output
    );
    Ok(())
}

#[test]
fn the_action_stops_retrying_a_tag_after_fifteen_minutes() -> TestResult {
    let ran = action("retry-window", &["502"], Some(DATE_500_SECONDS_PER_CALL))?;
    assert!(!ran.success);
    assert_eq!((ran.calls, ran.waits), (4, vec![1, 1]));
    Ok(())
}

#[test]
fn the_action_goes_to_the_legacy_tag_without_retrying_a_missing_asset() -> TestResult {
    let ran = action("retry-404", &["404", "ok"], None)?;
    assert!(ran.success, "{}", ran.output);
    assert_eq!(ran.install.installed()?, ran.install.binary);
    assert_eq!((ran.calls, ran.waits), (2, vec![]));
    Ok(())
}

#[test]
fn the_action_does_not_retry_an_over_size_asset_and_says_it_is_too_large() -> TestResult {
    let ran = action("retry-big", &["big"], None)?;
    assert!(!ran.success);
    assert_eq!((ran.calls, ran.waits), (2, vec![]));
    assert!(
        ran.output.contains("curl exit 63") && ran.output.contains("the file is larger than"),
        "{}",
        ran.output
    );
    Ok(())
}

#[test]
fn the_generator_install_succeeds_when_a_later_attempt_downloads_the_archive() -> TestResult {
    let ran = generator("generator-transient", &["cut", "502", "ok"], None)?;
    assert!(ran.success, "{}", ran.output);
    assert_eq!((ran.calls, &ran.waits), (3, &vec![1, 2]));
    let directory = generator_path(&ran)?;
    assert!(Path::new(directory.trim()).join("velnor-gen").is_file());
    Ok(())
}

#[test]
fn the_generator_install_reports_a_download_that_fails_four_times() -> TestResult {
    let ran = generator("generator-404", &["404"], None)?;
    assert!(!ran.success);
    assert_eq!((ran.calls, &ran.waits), (4, &vec![1, 2, 4]));
    assert!(
        ran.output
            .contains("::error title=velnor-gen::downloading velnor-gen.tar.gz failed"),
        "{}",
        ran.output
    );
    assert_eq!(generator_path(&ran)?, "");
    Ok(())
}

#[test]
fn the_generator_install_refuses_an_archive_with_another_digest() -> TestResult {
    let other = "0".repeat(64);
    let ran = generator("generator-digest", &["ok"], Some(&other))?;
    assert!(!ran.success);
    assert!(
        ran.output.contains("SHA-256 mismatch for velnor-gen.tar.gz"),
        "{}",
        ran.output
    );
    assert_eq!(generator_path(&ran)?, "");
    Ok(())
}

#[test]
fn the_scanner_install_reports_a_download_that_fails_four_times() -> TestResult {
    let ran = scanners("scanners-404", &["404"])?;
    assert!(!ran.success);
    assert_eq!((ran.calls, &ran.waits), (4, &vec![1, 2, 4]));
    assert!(
        ran.output.contains("download failed for gitleaks"),
        "{}",
        ran.output
    );
    assert_eq!(installed_scanners(&ran)?, 0);
    Ok(())
}

#[test]
fn the_scanner_install_checks_the_digest_of_the_retried_download() -> TestResult {
    let ran = scanners("scanners-retry", &["cut", "ok"])?;
    assert!(!ran.success);
    assert_eq!((ran.calls, &ran.waits), (2, &vec![1]));
    assert!(
        ran.output.contains("sha256 mismatch for gitleaks"),
        "{}",
        ran.output
    );
    assert_eq!(installed_scanners(&ran)?, 0);
    Ok(())
}
