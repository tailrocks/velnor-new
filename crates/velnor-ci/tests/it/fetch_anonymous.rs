// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::process::Output;

use crate::fetch::{Fixture, TOKEN, TestResult, script, serve};

const CLOSED: &str = "http://127.0.0.1:9";
const HOME: &str = "home/.cargo";

fn offline_cargo(fixture: &Fixture) -> TestResult {
    let log = fixture.repo.root().join("log");
    script(
        &fixture.repo.root().join("trusted/bin/cargo"),
        &format!(
            "env > {log}/cargo.env\necho \"$*\" > {log}/cargo.args\n[ -d \"$CARGO_HOME/git/db/dep-1\" ] && [ -f \"$CARGO_HOME/registry/index/idx/.cache/ab/crate\" ] && [ -f \"$CARGO_HOME/registry/cache/idx/crate-1.crate\" ] && [ -d \"$CARGO_HOME/registry/src/idx/crate-1\" ] || {{ echo 'a dependency is missing and the network is unreachable' >&2; exit 101; }}",
            log = log.display()
        ),
    )
}

fn fill(fixture: &Fixture, git: bool, registry: bool) -> TestResult {
    let home = fixture.repo.root().join(HOME);
    if git {
        fs::create_dir_all(home.join("git/db/dep-1"))?;
    }
    if registry {
        fs::create_dir_all(home.join("registry/index/idx/.cache/ab"))?;
        fs::write(home.join("registry/index/idx/.cache/ab/crate"), "entry")?;
        fs::create_dir_all(home.join("registry/cache/idx"))?;
        fs::write(home.join("registry/cache/idx/crate-1.crate"), "archive")?;
        fs::create_dir_all(home.join("registry/src/idx/crate-1"))?;
    }
    Ok(())
}

fn run(
    fixture: &Fixture,
    token: Option<&str>,
) -> Result<(Output, crate::fetch::Api), Box<dyn std::error::Error>> {
    let api = serve(204)?;
    let output = fixture.run_arguments(
        &api,
        token,
        None,
        &["--anonymous", "--manifest-path", "Cargo.toml"],
        &[
            ("HTTPS_PROXY", CLOSED),
            ("HTTP_PROXY", CLOSED),
            ("ALL_PROXY", CLOSED),
        ],
    );
    Ok((output, api))
}

#[test]
fn fetch_anonymous_a_git_dependency_and_a_registry_crate_in_the_home_fetch_with_the_network_unreachable()
-> TestResult {
    let fixture = Fixture::new("fetch-anonymous-present", 0)?;
    offline_cargo(&fixture)?;
    fill(&fixture, true, true)?;
    let (output, api) = run(&fixture, None)?;
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        fixture.log("cargo.args").trim(),
        "fetch --locked --manifest-path Cargo.toml --offline"
    );
    let environment = fixture.log("cargo.env");
    for wanted in [
        "GIT_ALLOW_PROTOCOL=https",
        "core.hooksPath",
        "HTTPS_PROXY=http://127.0.0.1:9",
    ] {
        assert!(environment.contains(wanted), "{wanted}\n{environment}");
    }
    for forbidden in ["extraheader", "insteadOf", "AUTHORIZATION"] {
        assert!(
            !environment.contains(forbidden),
            "{forbidden}\n{environment}"
        );
    }
    for wanted in [
        "RUSTC=rustc",
        "CARGO_BUILD_RUSTC=rustc",
        "RUSTC_WRAPPER=\n",
        "RUSTC_WORKSPACE_WRAPPER=\n",
        "CARGO_BUILD_RUSTC_WRAPPER=\n",
        "CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER=\n",
    ] {
        assert!(environment.contains(wanted), "{wanted}\n{environment}");
    }
    assert!(
        api.requests.lock().map_err(|e| e.to_string())?.is_empty(),
        "nothing is revoked"
    );
    Ok(())
}

#[test]
fn fetch_anonymous_uses_an_installed_toolchain_when_the_project_toolchain_is_uninstalled()
-> TestResult {
    let fixture = Fixture::new("fetch-anonymous-toolchain", 0)?;
    let root = fixture.repo.root();
    fixture
        .repo
        .write_unstaged("rust-toolchain.toml", "[toolchain]\nchannel = '99.0.0'\n");
    offline_cargo(&fixture)?;
    fill(&fixture, true, true)?;
    let rustup_home = root.join("home/.rustup");
    let installed_cargo = rustup_home.join("toolchains/stable/bin/cargo");
    fs::create_dir_all(installed_cargo.parent().ok_or("cargo parent")?)?;
    fs::create_dir_all(&rustup_home)?;
    let log = root.join("log");
    script(
        &root.join("trusted/bin/rustup"),
        &format!(
            "[ \"$RUSTUP_AUTO_INSTALL\" = 0 ] || exit 2\n[ ! -f rust-toolchain.toml ] || exit 3\nprintf '%s %s\\n' \"$1\" \"$2\" >> {}/rustup.args\ncase \"$1 $2\" in\n  'show active-toolchain') echo 'stable (default)' ;;\n  'which cargo') echo \"$RUSTUP_HOME/toolchains/stable/bin/cargo\" ;;\n  *) exit 1 ;;\nesac",
            log.display()
        ),
    )?;
    script(
        &installed_cargo,
        &format!(
            "env > {}/installed-cargo.env\necho \"$*\" > {}/installed-cargo.args\n[ \"$RUSTUP_TOOLCHAIN\" = stable ] && [ -d \"$CARGO_HOME/git/db/dep-1\" ] && [ -f \"$CARGO_HOME/registry/index/idx/.cache/ab/crate\" ] && [ -f \"$CARGO_HOME/registry/cache/idx/crate-1.crate\" ] && [ -d \"$CARGO_HOME/registry/src/idx/crate-1\" ]",
            log.display(),
            log.display()
        ),
    )?;

    let (output, api) = run(&fixture, None)?;

    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        fixture.log("installed-cargo.args").trim(),
        "fetch --locked --manifest-path Cargo.toml --offline"
    );
    assert!(fixture.log("rustup.args").contains("show active-toolchain"));
    assert!(fixture.log("rustup.args").contains("which cargo"));
    assert!(
        fixture
            .log("installed-cargo.env")
            .contains("RUSTUP_TOOLCHAIN=stable")
    );
    assert!(
        fixture
            .log("installed-cargo.env")
            .contains("RUSTUP_AUTO_INSTALL=0")
    );
    assert!(api.requests.lock().map_err(|e| e.to_string())?.is_empty());
    Ok(())
}

#[test]
fn fetch_anonymous_a_git_dependency_or_a_registry_crate_the_home_lacks_fails_closed() -> TestResult
{
    for (git, registry, label) in [
        (false, true, "git"),
        (true, false, "registry"),
        (false, false, "both"),
    ] {
        let fixture = Fixture::new(&format!("fetch-anonymous-missing-{label}"), 0)?;
        offline_cargo(&fixture)?;
        fill(&fixture, git, registry)?;
        let (output, api) = run(&fixture, None)?;
        assert!(!output.status.success(), "{label}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("cargo fetch for") && stderr.contains("lack a dependency"),
            "{label}: {stderr}"
        );
        assert!(!stderr.contains("fork"), "{label}: {stderr}");
        assert!(api.requests.lock().map_err(|e| e.to_string())?.is_empty());
    }
    Ok(())
}

#[test]
fn fetch_anonymous_refuses_a_set_private_token_before_running_anything() -> TestResult {
    let fixture = Fixture::new("fetch-anonymous-token", 0)?;
    offline_cargo(&fixture)?;
    let (output, api) = run(&fixture, Some(TOKEN))?;
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("VELNOR_PRIVATE_TOKEN"));
    assert_eq!(fixture.log("cargo.args"), "");
    assert!(
        api.requests.lock().map_err(|e| e.to_string())?.is_empty(),
        "nothing is revoked"
    );
    Ok(())
}

#[test]
fn fetch_anonymous_a_stage_directory_under_the_runner_temp_is_a_cargo_home_for_the_token_fetch()
-> TestResult {
    let fixture = Fixture::new("fetch-stage-home", 0)?;
    let root = fixture.repo.root();
    let temp = root.join("runner-temp");
    let stage = temp.join("velnor-sources/test-a");
    fs::create_dir_all(stage.join("git/db"))?;
    fs::create_dir_all(temp.join("elsewhere"))?;
    let temp_text = temp.display().to_string();
    let extra = [("RUNNER_TEMP", temp_text.as_str())];
    for (home, accepted) in [
        (stage.clone(), true),
        (temp.join("elsewhere"), false),
        (temp.join("velnor-sources/test-a/../../elsewhere"), false),
    ] {
        let api = serve(204)?;
        let output = fixture.run_with(
            &api,
            Some(TOKEN),
            Some(&home.display().to_string()),
            &["Cargo.toml"],
            &extra,
        );
        assert_eq!(
            output.status.success(),
            accepted,
            "{}: {output:?}",
            home.display()
        );
    }
    Ok(())
}
