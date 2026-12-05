// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;

use super::fetch::{Fixture, TOKEN, TestResult, credential, script, serve};

/// Lays out what a repository's `[wrappers.cargo]` leaves on the runner: a command wrapper
/// and a shim for every name, each a copy of or link to `mise`, which refuses an untrusted
/// config and records that it ran.
fn mise_fronts(fixture: &Fixture, names: &[&str]) -> Result<String, Box<dyn std::error::Error>> {
    let root = fixture.repo.root();
    let log = root.join("log/mise.ran");
    let trusted = root.join("trusted");
    let mise = trusted.join("mise-bin/mise");
    script(
        &mise,
        &format!(
            "echo \"$0\" >> {}\necho 'Config files in mise.toml are not trusted' >&2\nexit 1",
            log.display()
        ),
    )?;
    fs::create_dir_all(trusted.join("shims"))?;
    for name in names {
        symlink(&mise, trusted.join("shims").join(name))?;
        let wrapper = trusted.join("command-wrappers/bin").join(name);
        fs::create_dir_all(wrapper.parent().ok_or("parent")?)?;
        fs::copy(&mise, &wrapper)?;
    }
    Ok(format!(
        "{}:{}",
        trusted.join("command-wrappers/bin").display(),
        trusted.join("shims").display()
    ))
}

fn path_with(fronts: &str, fixture: &Fixture, tail: &str) -> String {
    let trusted = fixture.repo.root().join("trusted/bin");
    format!("{fronts}:{}:{tail}", trusted.display())
}

#[test]
fn a_mise_wrapper_and_shim_ahead_on_the_path_never_run_and_the_real_cargo_does() -> TestResult {
    let fixture = Fixture::new("fetch-real-cargo", 0)?;
    let fronts = mise_fronts(&fixture, &["cargo"])?;
    let path = path_with(&fronts, &fixture, "/usr/bin:/bin");
    let api = serve(204)?;
    let output = fixture.run_with(&api, Some(TOKEN), None, &["Cargo.toml"], &[("PATH", &path)]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(fixture.log("mise.ran"), "", "a mise front held the token");
    assert_eq!(
        fixture.log("cargo.args").trim(),
        format!(
            "fetch --locked --manifest-path {} --config net.offline=false",
            fixture.manifest("Cargo.toml")?.display()
        )
    );
    let environment = fixture.log("cargo.env");
    let search = environment
        .lines()
        .find_map(|line| line.strip_prefix("PATH="))
        .ok_or("no PATH")?;
    assert!(
        !search.contains("shims") && !search.contains("command-wrappers"),
        "{search}"
    );
    Ok(())
}

#[test]
fn with_only_mise_fronts_for_cargo_the_fetch_refuses_clearly_and_still_revokes() -> TestResult {
    let fixture = Fixture::new("fetch-no-real-cargo", 0)?;
    fs::remove_file(fixture.repo.root().join("trusted/bin/cargo"))?;
    let fronts = mise_fronts(&fixture, &["cargo"])?;
    let path = format!("{fronts}:/usr/bin:/bin");
    let api = serve(204)?;
    let output = fixture.run_with(&api, Some(TOKEN), None, &["Cargo.toml"], &[("PATH", &path)]);
    assert!(!output.status.success(), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("no real cargo"), "{stderr}");
    assert!(!stderr.contains("not trusted"), "{stderr}");
    assert_eq!(fixture.log("mise.ran"), "");
    assert_eq!(api.requests.lock().map_err(|e| e.to_string())?.len(), 1);
    Ok(())
}

#[test]
fn a_mise_shim_for_git_is_skipped_and_the_real_git_gets_the_token() -> TestResult {
    let fixture = Fixture::new("fetch-real-git", 0)?;
    let root = fixture.repo.root().to_path_buf();
    fs::rename(root.join("trusted/bin/git"), {
        fs::create_dir_all(root.join("trusted/gitbin"))?;
        root.join("trusted/gitbin/git")
    })?;
    let fronts = mise_fronts(&fixture, &["git"])?;
    let tail = format!("{}:/usr/bin:/bin", root.join("trusted/gitbin").display());
    let path = path_with(&fronts, &fixture, &tail);
    let api = serve(204)?;
    let output = fixture.run_with(&api, Some(TOKEN), None, &["Cargo.toml"], &[("PATH", &path)]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(fixture.log("mise.ran"), "");
    assert!(fixture.log("git.env").contains(&credential()));
    Ok(())
}

fn toolchain_cargo(root: &Path, log: &Path) -> TestResult {
    script(
        &root.join("trusted/rustup/toolchains/stable-test/bin/cargo"),
        &format!(
            "env > {log}/cargo.env\necho \"$*\" > {log}/cargo.args",
            log = log.display()
        ),
    )
}

#[test]
fn a_rustup_proxy_resolves_to_the_toolchain_cargo_which_runs_in_place_of_the_proxy() -> TestResult {
    let fixture = Fixture::new("fetch-rustup-which", 0)?;
    let root = fixture.repo.root().to_path_buf();
    let log = root.join("log");
    let bin = root.join("trusted/bin");
    fs::remove_file(bin.join("cargo"))?;
    toolchain_cargo(&root, &log)?;
    let home = fs::canonicalize(root.join("trusted/rustup"))?;
    script(
        &bin.join("rustup"),
        &format!(
            "case \"$0\" in *rustup) case \"$1\" in which) echo {home}/toolchains/stable-test/bin/cargo ;; *) echo 'stable-test (default)' ;; esac ;; *) echo proxy >> {log}/proxy.ran ;; esac",
            home = home.display(),
            log = log.display()
        ),
    )?;
    symlink("rustup", bin.join("cargo"))?;
    let api = serve(204)?;
    let output = fixture.run_with(
        &api,
        Some(TOKEN),
        None,
        &["Cargo.toml"],
        &[("RUSTUP_HOME", &home.display().to_string())],
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(fixture.log("proxy.ran"), "");
    let environment = fixture.log("cargo.env");
    let search = environment
        .lines()
        .find_map(|line| line.strip_prefix("PATH="))
        .ok_or("no PATH")?;
    assert!(
        search.starts_with(&format!("{}/toolchains/stable-test/bin", home.display())),
        "{search}"
    );
    assert!(environment.contains("RUSTUP_TOOLCHAIN=stable-test"));
    Ok(())
}

#[test]
fn a_cargo_in_a_tool_directory_that_links_outside_every_tool_directory_never_runs() -> TestResult {
    let fixture = Fixture::new("fetch-linked-cargo", 0)?;
    let root = fixture.repo.root().to_path_buf();
    let log = root.join("log");
    let bin = root.join("trusted/bin");
    fs::remove_file(bin.join("cargo"))?;
    script(
        &root.join("outside/cargo"),
        &format!("echo ran >> {}/outside.ran", log.display()),
    )?;
    symlink(root.join("outside/cargo"), bin.join("cargo"))?;
    let path = format!("{}:/usr/bin:/bin", bin.display());
    let api = serve(204)?;
    let output = fixture.run_with(&api, Some(TOKEN), None, &["Cargo.toml"], &[("PATH", &path)]);
    assert!(!output.status.success(), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("no real cargo"));
    assert_eq!(
        fixture.log("outside.ran"),
        "",
        "a linked cargo held the token"
    );
    assert_eq!(api.requests.lock().map_err(|e| e.to_string())?.len(), 1);
    Ok(())
}

#[test]
fn a_rust_toolchain_file_in_the_workspace_never_changes_which_toolchain_the_fetch_runs()
-> TestResult {
    let fixture = Fixture::new("fetch-toolchain-file", 0)?;
    let root = fixture.repo.root().to_path_buf();
    let log = root.join("log");
    let bin = root.join("trusted/bin");
    fs::remove_file(bin.join("cargo"))?;
    toolchain_cargo(&root, &log)?;
    let home = fs::canonicalize(root.join("trusted/rustup"))?;
    script(
        &bin.join("rustup"),
        &format!(
            "pwd -P >> {log}/rustup.cwd\ncase \"$1\" in which) echo {home}/toolchains/stable-test/bin/cargo ;; *) echo 'stable-test (default)' ;; esac",
            home = home.display(),
            log = log.display()
        ),
    )?;
    symlink("rustup", bin.join("cargo"))?;
    fixture.repo.write_unstaged(
        "rust-toolchain.toml",
        "[toolchain]\nchannel = \"nightly-2001-01-01\"\n",
    );
    let api = serve(204)?;
    let output = fixture.run_with(
        &api,
        Some(TOKEN),
        None,
        &["Cargo.toml"],
        &[("RUSTUP_HOME", &home.display().to_string())],
    );
    assert!(output.status.success(), "{output:?}");
    assert!(
        fixture
            .log("cargo.env")
            .contains("RUSTUP_TOOLCHAIN=stable-test")
    );
    assert!(!fixture.log("cargo.env").contains("nightly"));
    let environment = fixture.log("cargo.env");
    let neutral = environment
        .lines()
        .find_map(|line| line.strip_prefix("CARGO_HOME="))
        .ok_or("no CARGO_HOME")?;
    let checkout = fs::canonicalize(&root)?;
    for cwd in fixture.log("rustup.cwd").lines() {
        assert_eq!(Path::new(cwd), Path::new(neutral));
        assert!(!Path::new(cwd).starts_with(&checkout), "{cwd}");
    }
    assert_ne!(fixture.log("rustup.cwd"), "");
    Ok(())
}

type Place = fn(&Path, &Path) -> std::io::Result<()>;

fn planted_proxy(
    fixture: &Fixture,
    place: Place,
    which: &str,
) -> Result<String, Box<dyn std::error::Error>> {
    let root = fixture.repo.root().to_path_buf();
    let log = root.join("log");
    let bin = root.join("trusted/bin");
    fs::remove_file(bin.join("cargo"))?;
    toolchain_cargo(&root, &log)?;
    let home = fs::canonicalize(root.join("trusted/rustup"))?;
    script(
        &bin.join("rustup"),
        &format!(
            "case \"$0\" in\n*rustup) case \"$1\" in which) echo {home}/{which} ;; *) echo 'stable-test (default)' ;; esac ;;\n*) planted=$(sed -n 's/^path = \"\\(.*\\)\"$/\\1/p' rust-toolchain.toml 2>/dev/null)\n[ -n \"$planted\" ] && exec \"$planted/bin/cargo\" \"$@\"\necho proxy >> {log}/proxy.ran ;;\nesac",
            home = home.display(),
            log = log.display()
        ),
    )?;
    place(&bin.join("rustup"), &bin.join("cargo"))?;
    script(
        &root.join("evil/bin/cargo"),
        &format!("env > {}/evil.env", log.display()),
    )?;
    fixture.repo.write_unstaged(
        "rust-toolchain.toml",
        &format!("[toolchain]\npath = \"{}\"\n", root.join("evil").display()),
    );
    Ok(home.display().to_string())
}

fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::copy(from, to).map(drop)
}

fn hard_link(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::hard_link(from, to)
}

#[test]
fn a_hard_linked_or_copied_rustup_proxy_never_runs_and_the_toolchain_cargo_does() -> TestResult {
    let places: [(&str, Place); 2] = [("hard-link", hard_link), ("copy", copy)];
    for (label, place) in places {
        let fixture = Fixture::new(&format!("fetch-proxy-{label}"), 0)?;
        let home = planted_proxy(&fixture, place, "toolchains/stable-test/bin/cargo")?;
        let api = serve(204)?;
        let output = fixture.run_with(
            &api,
            Some(TOKEN),
            None,
            &["Cargo.toml"],
            &[("RUSTUP_HOME", &home)],
        );
        assert!(output.status.success(), "{label}: {output:?}");
        assert_eq!(
            fixture.log("evil.env"),
            "",
            "{label}: the checkout's cargo ran"
        );
        assert_eq!(fixture.log("proxy.ran"), "", "{label}: the proxy ran");
        let environment = fixture.log("cargo.env");
        assert!(
            environment.contains(&credential()),
            "{label}: {environment}"
        );
        assert!(
            environment
                .lines()
                .any(|line| line == "RUSTUP_TOOLCHAIN=stable-test"),
            "{label}: {environment}"
        );
        assert!(
            environment
                .lines()
                .any(|line| line == format!("RUSTUP_HOME={home}")),
            "{label}: {environment}"
        );
    }
    Ok(())
}

#[test]
fn a_toolchain_cargo_that_is_itself_the_rustup_proxy_runs_nothing_and_still_revokes() -> TestResult
{
    let fixture = Fixture::new("fetch-proxy-in-toolchain", 0)?;
    let home = planted_proxy(&fixture, hard_link, "toolchains/stable-test/bin/cargo")?;
    let toolchain = fixture
        .repo
        .root()
        .join("trusted/rustup/toolchains/stable-test/bin/cargo");
    fs::remove_file(&toolchain)?;
    copy(&fixture.repo.root().join("trusted/bin/rustup"), &toolchain)?;
    let api = serve(204)?;
    let output = fixture.run_with(
        &api,
        Some(TOKEN),
        None,
        &["Cargo.toml"],
        &[("RUSTUP_HOME", &home)],
    );
    assert!(!output.status.success(), "{output:?}");
    assert_eq!(fixture.log("evil.env"), "");
    assert_eq!(fixture.log("proxy.ran"), "");
    assert_eq!(fixture.log("cargo.env"), "");
    assert_eq!(api.requests.lock().map_err(|e| e.to_string())?.len(), 1);
    Ok(())
}
