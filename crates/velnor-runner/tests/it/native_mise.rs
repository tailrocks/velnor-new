// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::process::Command;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};

use crate::mise_job_home::BASE_URL;
use crate::mise_server::{Reply, Server};
use crate::mise_world::{VERSION, World, assert_failed, job_fixture, sha256_hex};

#[test]
fn mise_action_calls_mise_with_the_environment_of_a_ready_store_run() -> Result<()> {
    let world = World::new()?;
    world.install_mise()?;
    world.init_workspace(true)?;
    let job = world.with_final_script(
        &job_fixture("mise_action_ok"),
        "echo \"later=${MISE_CACHE_DIR-unset} $MISE_AUTO_INSTALL ${MISE_TRUSTED_CONFIG_PATHS-unset} ${MISE_YES-unset} ${MISE_SHIMS_DIR-unset}\"",
    )?;
    let ran = world.run(&job, &[])?;
    assert!(ran.has_line("job succeeded"), "{}", ran.stdout);
    let calls = world.calls();
    assert_eq!(
        calls.first().map(|call| call.argv.as_str()),
        Some("config ls --json")
    );
    for call in &calls {
        let root = call.root();
        assert_eq!(
            call.env_value("MISE_DATA_DIR"),
            world.data_dir().display().to_string()
        );
        assert_eq!(
            call.env_value("MISE_CACHE_DIR"),
            format!("{}/cache", root.display())
        );
        assert_eq!(
            call.env_value("MISE_TRUSTED_CONFIG_PATHS"),
            format!("{}/config", root.display())
        );
    }
    let later = "later=unset false unset unset unset";
    assert!(ran.has_line(later), "{later}\n{}", ran.stdout);
    Ok(())
}

#[test]
fn mise_action_exports_path_and_env() -> Result<()> {
    let world = World::new()?;
    let binary = world.install_mise()?;
    world.init_workspace(true)?;
    let ran = world.run(&job_fixture("mise_action_ok"), &[])?;
    for expected in [
        "foo=".to_owned(),
        "tooly-ran".to_owned(),
        format!("data={}", world.data_dir().display()),
        "secret=".to_owned(),
        binary.display().to_string(),
        "job succeeded".to_owned(),
    ] {
        assert!(ran.has_line(&expected), "{expected}\n{}", ran.stdout);
    }
    assert!(!ran.stdout.contains("s3cr3t-value"), "{}", ran.stdout);
    Ok(())
}

#[test]
fn mise_action_masks_a_secret_that_contains_command_escapes() -> Result<()> {
    let world = World::new()?;
    world.install_mise()?;
    world.init_workspace(true)?;
    world.configure_double(&[("SECRET", "tok%25en%0Aline")])?;
    let job = world.with_final_script(
        &job_fixture("mise_action_ok"),
        "echo \"leak=tok%25en%0Aline\"",
    )?;
    let ran = world.run(&job, &[])?;
    assert!(ran.has_line("job succeeded"), "{}", ran.stdout);
    assert!(ran.has_line("leak=***"), "{}", ran.stdout);
    assert!(!ran.stdout.contains("tok%25en"), "{}", ran.stdout);
    Ok(())
}

#[test]
fn mise_action_rejects_sha256_mismatch() -> Result<()> {
    let world = World::new()?;
    let binary = world.install_mise()?;
    world.init_workspace(true)?;
    let ran = world.run(&job_fixture("mise_action_bad_sha"), &[])?;
    assert_failed(&ran, &format!("mise {VERSION} sha256 mismatch"));
    assert_eq!(world.mise_calls(), Vec::<String>::new());
    let matching = world.with_text(
        &job_fixture("mise_action_bad_sha"),
        &[(&"0".repeat(64), &sha256_hex(&binary)?)],
    )?;
    let ran = world.run(&matching, &[])?;
    assert!(ran.has_line("job succeeded"), "{}", ran.stdout);
    Ok(())
}

#[test]
fn mise_action_skips_sha_check_for_empty_value() -> Result<()> {
    let world = World::new()?;
    world.install_mise()?;
    world.init_workspace(true)?;
    let ran = world.run(&job_fixture("mise_action_ok"), &[])?;
    assert!(ran.has_line("job succeeded"), "{}", ran.stdout);
    assert_eq!(world.mise_runs(), 1);
    Ok(())
}

#[test]
fn mise_action_fails_closed_on_the_no_digest_sentinel() -> Result<()> {
    let world = World::new()?;
    world.install_mise()?;
    world.init_workspace(true)?;
    let sentinel = world.with_text(
        &job_fixture("mise_action_ok"),
        &[(
            "\"lit\": \"\"",
            "\"lit\": \"no-mise-digest-for-this-runner\"",
        )],
    )?;
    let ran = world.run(&sentinel, &[])?;
    assert_failed(&ran, &format!("mise {VERSION} sha256 mismatch"));
    assert_eq!(world.mise_calls(), Vec::<String>::new());
    Ok(())
}

#[test]
fn mise_action_prepends_tool_dirs_in_mise_order_without_duplicating_the_inherited_path()
-> Result<()> {
    let world = World::new()?;
    let binary = world.install_mise()?;
    world.init_workspace(true)?;
    let job = world.with_final_script(&job_fixture("mise_action_ok"), "echo \"path=$PATH\"")?;
    let directory = world.binary_dir();
    let extra = directory.join("zz-extra");
    std::fs::create_dir_all(&extra)?;
    world.configure_double(&[("EXTRA_DIR", &extra.to_string_lossy())])?;
    let ran = world.run(&job, &[("PATH", "/zz-inherited:/usr/bin:/bin")])?;
    assert!(ran.has_line("job succeeded"), "{}", ran.stdout);
    let shims = world
        .calls()
        .first()
        .map_or_default(|call| call.env_value("MISE_SHIMS_DIR"));
    let expected = format!(
        "path={}/tool-bin:{}:{}:{}:/zz-inherited:/usr/bin:/bin",
        directory.display(),
        extra.display(),
        shims,
        binary
            .parent()
            .map_or_else(String::new, |dir| dir.display().to_string())
    );
    assert!(ran.has_line(&expected), "{expected}\n{}", ran.stdout);
    Ok(())
}

#[test]
fn mise_action_refuses_an_inherited_entry_that_mise_promotes() -> Result<()> {
    let rows = [
        ("/usr/bin", "0", ""),
        ("/usr/bin", "1", ""),
        ("/b", "1", "1"),
    ];
    for (promote, no_paths, drop_promoted) in rows {
        let world = World::new()?;
        world.install_mise()?;
        world.init_workspace(true)?;
        let job = world.with_final_script(&job_fixture("mise_action_ok"), "echo \"path=$PATH\"")?;
        world.configure_double(&[
            ("PROMOTE", promote),
            ("NO_PATHS", no_paths),
            ("DROP_PROMOTED", drop_promoted),
        ])?;
        let ran = world.run(&job, &[("PATH", "/a:/b:/usr/bin:/bin")])?;
        assert_failed(
            &ran,
            &format!("mise policy: PATH entry {promote} is outside the read-only tools store"),
        );
        assert!(!ran.stdout.contains("path="), "{promote}\n{}", ran.stdout);
    }
    Ok(())
}

#[test]
fn mise_action_publishes_cache_hit_false_when_caching_is_disabled() -> Result<()> {
    let world = World::new()?;
    world.install_mise()?;
    world.init_workspace(true)?;
    let job = world.with_final_script(
        &job_fixture("mise_action_ok"),
        "echo \"hit=${{ steps.mise.outputs.cache-hit }}\"",
    )?;
    let ran = world.run(&job, &[])?;
    assert!(ran.has_line("hit=false"), "{}", ran.stdout);
    Ok(())
}

#[test]
fn mise_action_cancelled_during_the_path_probe_cancels_the_job() -> Result<()> {
    let world = World::new()?;
    world.install_mise()?;
    world.init_workspace(true)?;
    let hung = world.temp().join("paths-hung");
    let hung_text = hung.to_string_lossy().into_owned();
    let job = world.only_first_step(&job_fixture("mise_action_ok"))?;
    world.allow_mise_writes(world.temp());
    world.configure_double(&[("HANG_PATHS", &hung_text)])?;
    let runner = world.start(&job, &[])?;
    let deadline = Instant::now() + Duration::from_secs(10);
    while !hung.exists() {
        if Instant::now() > deadline {
            bail!("the path probe never started");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let signalled = Command::new("kill")
        .args(["-TERM", &runner.id().to_string()])
        .status()
        .context("run kill")?;
    assert!(signalled.success());
    let output = runner
        .wait_with_output()
        .context("wait for velnor-runner")?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(!stdout.contains("job succeeded"), "{stdout}");
    assert!(stdout.contains("cancelled"), "{stdout}");
    Ok(())
}

#[test]
fn mise_action_puts_the_job_shims_dir_on_the_path() -> Result<()> {
    let world = World::new()?;
    world.install_mise()?;
    world.init_workspace(true)?;
    let job = world.with_final_script(&job_fixture("mise_action_ok"), "echo \"path=$PATH\"")?;
    let ran = world.run(&job, &[])?;
    let shims = world
        .calls()
        .first()
        .map_or_default(|call| call.env_value("MISE_SHIMS_DIR"));
    assert!(shims.ends_with("/mise-shims"), "{shims}");
    let path = ran
        .lines()
        .into_iter()
        .find_map(|line| line.strip_prefix("path="))
        .map_or_default(str::to_owned);
    assert!(path.split(':').any(|entry| entry == shims), "{path}");
    Ok(())
}

#[test]
fn mise_action_keeps_the_callers_mise_environment() -> Result<()> {
    let world = World::new()?;
    world.install_mise()?;
    world.init_workspace(true)?;
    let job = world.with_job_env(
        &job_fixture("mise_action_ok"),
        &[("MISE_YES", "0"), ("MISE_TRUSTED_CONFIG_PATHS", "/x")],
    )?;
    let job =
        world.with_final_script(&job, "echo \"later=$MISE_YES $MISE_TRUSTED_CONFIG_PATHS\"")?;
    let ran = world.run(&job, &[])?;
    assert!(ran.has_line("job succeeded"), "{}", ran.stdout);
    assert!(ran.has_line("later=0 /x"), "{}", ran.stdout);
    let calls = world.calls();
    assert!(calls.len() > 1, "{} calls", calls.len());
    for call in &calls {
        assert_eq!(call.env_value("MISE_YES"), "1", "{}", call.argv);
        assert_eq!(
            call.env_value("MISE_TRUSTED_CONFIG_PATHS"),
            format!("{}/config", call.root().display()),
            "{}",
            call.argv
        );
    }
    Ok(())
}

#[test]
fn mise_action_falls_back_to_the_job_source_when_the_ready_store_lacks_the_binary() -> Result<()> {
    let world = World::new()?;
    world.init_workspace(true)?;
    let server = Server::serve(Reply::Body(Vec::new()))?;
    let ran = world.run(
        &job_fixture("mise_action_ok"),
        &[(BASE_URL, &server.base())],
    )?;
    assert_failed(&ran, &format!("mise {VERSION} sha256 mismatch"));
    assert_eq!(world.mise_calls(), Vec::<String>::new());
    assert_eq!(server.requests().len(), 1, "{:?}", server.requests());
    Ok(())
}

#[test]
fn mise_action_rejects_untracked_mise_lock() -> Result<()> {
    let world = World::new()?;
    world.install_mise()?;
    world.init_workspace(false)?;
    let ran = world.run(&job_fixture("mise_action_ok"), &[])?;
    assert_failed(
        &ran,
        "mise policy: mise.lock is missing from the trusted commit or is not a regular file",
    );
    assert_eq!(world.mise_calls(), Vec::<String>::new());
    Ok(())
}

#[test]
fn mise_action_exports_the_git_config_parameters_guard_to_later_steps() -> Result<()> {
    let world = World::new()?;
    world.install_mise()?;
    world.init_workspace(true)?;
    let job = world.with_final_script(
        &job_fixture("mise_action_ok"),
        "echo \"gcp=$GIT_CONFIG_PARAMETERS\"",
    )?;
    let ran = world.run(&job, &[])?;
    assert!(ran.has_line("job succeeded"), "{}", ran.stdout);
    assert!(
        ran.has_line("gcp='core.fsmonitor=false' 'gc.auto=0' 'maintenance.auto=false'"),
        "{}",
        ran.stdout
    );
    Ok(())
}

#[test]
fn a_later_step_environment_cannot_override_the_git_config_parameters_guard() -> Result<()> {
    let world = World::new()?;
    world.install_mise()?;
    world.init_workspace(true)?;
    let job = world.with_final_script(
        &job_fixture("mise_action_ok"),
        "echo \"gcp=$GIT_CONFIG_PARAMETERS\"",
    )?;
    let job = world.with_leading_script(
        &job,
        "echo \"GIT_CONFIG_PARAMETERS='core.fsmonitor=true'\" >> \"$GITHUB_ENV\"",
    )?;
    let ran = world.run(&job, &[])?;
    assert!(ran.has_line("job succeeded"), "{}", ran.stdout);
    assert!(
        ran.has_line("gcp='core.fsmonitor=false' 'gc.auto=0' 'maintenance.auto=false'"),
        "{}",
        ran.stdout
    );
    Ok(())
}
