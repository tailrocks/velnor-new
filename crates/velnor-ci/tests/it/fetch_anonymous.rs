// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::os::unix::fs::symlink;
use std::process::Output;

use crate::fetch::{Fixture, TOKEN, TestResult, script, serve};
use crate::io::Repo;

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
    run_at(fixture, token, "Cargo.toml")
}

fn run_at(
    fixture: &Fixture,
    token: Option<&str>,
    manifest: &str,
) -> Result<(Output, crate::fetch::Api), Box<dyn std::error::Error>> {
    let api = serve(204)?;
    let output = fixture.run_arguments(
        &api,
        token,
        None,
        &["--anonymous", "--manifest-path", manifest],
        &[
            ("HTTPS_PROXY", CLOSED),
            ("HTTP_PROXY", CLOSED),
            ("ALL_PROXY", CLOSED),
        ],
    );
    Ok((output, api))
}

#[test]
fn fetch_anonymous_sees_the_home_sources_through_a_home_without_credentials() -> TestResult {
    let fixture = Fixture::new("fetch-anonymous-present", 0)?;
    let root = fixture.repo.root();
    let log = root.join("log");
    offline_cargo(&fixture)?;
    fill(&fixture, true, true)?;
    let home = root.join(HOME);
    for file in ["credentials.toml", "credentials"] {
        fs::write(home.join(file), "token")?;
    }
    for file in [".netrc", ".gitconfig"] {
        fs::write(root.join("home").join(file), "secret")?;
    }
    script(
        &root.join("trusted/bin/cargo"),
        &format!(
            "env > {log}/cargo.env\necho \"$*\" > {log}/cargo.args\nfor file in \"$CARGO_HOME/credentials.toml\" \"$CARGO_HOME/credentials\" \"$HOME/.netrc\" \"$HOME/.gitconfig\"; do [ ! -e \"$file\" ] || exit 9; done\n[ -d \"$CARGO_HOME/git/db/dep-1\" ] && [ -f \"$CARGO_HOME/registry/index/idx/.cache/ab/crate\" ] && [ -f \"$CARGO_HOME/registry/cache/idx/crate-1.crate\" ] || exit 101\necho new > \"$CARGO_HOME/registry/cache/idx/public-1.crate\"\nmkdir \"$CARGO_HOME/git/db/public-1\"",
            log = log.display()
        ),
    )?;
    let api = serve(204)?;
    let output = fixture.run_arguments(
        &api,
        None,
        None,
        &["--anonymous", "--manifest-path", "Cargo.toml"],
        &[
            ("CARGO_REGISTRIES_X_TOKEN", "leak"),
            ("CARGO_REGISTRY_TOKEN", "leak"),
            ("GITHUB_TOKEN", "leak"),
            ("SSH_AUTH_SOCK", "leak"),
        ],
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        fixture.log("cargo.args").trim(),
        "fetch --locked --manifest-path Cargo.toml --config net.offline=false"
    );
    let environment = fixture.log("cargo.env");
    for wanted in ["GIT_ALLOW_PROTOCOL=https", "core.hooksPath"] {
        assert!(environment.contains(wanted), "{wanted}\n{environment}");
    }
    for forbidden in ["extraheader", "insteadOf", "AUTHORIZATION", "leak"] {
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
    assert!(home.join("registry/cache/idx/public-1.crate").is_file());
    assert!(home.join("git/db/public-1").is_dir());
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
        "fetch --locked --manifest-path Cargo.toml --config net.offline=false"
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
fn fetch_anonymous_fails_without_revoking_when_cargo_cannot_get_a_dependency() -> TestResult {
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
            stderr.contains("cargo fetch for")
                && stderr.contains("a private dependency is not in the opened sources"),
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

#[test]
fn fetch_anonymous_refuses_a_registry_token_in_a_config_cargo_would_read() -> TestResult {
    let fixture = Fixture::new("fetch-anonymous-config-token", 0)?;
    offline_cargo(&fixture)?;
    fill(&fixture, true, true)?;
    let config = fixture.repo.root().join(".cargo");
    fs::create_dir_all(&config)?;
    fs::write(
        config.join("config.toml"),
        "[registries.acme]\ntoken = \"abc\"\n",
    )?;
    let (output, _) = run(&fixture, None)?;
    assert!(!output.status.success(), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("holds a registry token"));
    assert_eq!(fixture.log("cargo.args"), "");

    for (label, token) in [("linked", false), ("linked-token", true)] {
        let fixture = Fixture::new(&format!("fetch-anonymous-{label}"), 0)?;
        offline_cargo(&fixture)?;
        fill(&fixture, true, true)?;
        let outside = Repo::empty(&format!("fetch-anonymous-{label}-outside"));
        let project = outside.root().join("project");
        fs::create_dir_all(&project)?;
        fs::copy(
            fixture.repo.root().join("Cargo.toml"),
            project.join("Cargo.toml"),
        )?;
        if token {
            let config = outside.root().join(".cargo");
            fs::create_dir_all(&config)?;
            fs::write(config.join("config.toml"), "[registry]\ntoken = \"abc\"\n")?;
        }
        symlink(&project, fixture.repo.root().join("svc"))?;
        let (output, _) = run_at(&fixture, None, "svc/Cargo.toml")?;
        let errors = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.success(), !token, "{label}: {errors}");
        assert_eq!(
            errors.contains("holds a registry token"),
            token,
            "{label}: {errors}"
        );
        assert_eq!(fixture.log("cargo.args").is_empty(), token, "{label}");
    }
    Ok(())
}
