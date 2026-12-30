// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use super::{Fixture, OK, TestResult, refused, stderr};

fn child_cargo_home(
    label: &str,
    variables: &[(&str, Option<&str>)],
) -> Result<(Fixture, String), Box<dyn Error>> {
    let fixture = Fixture::new(&format!("checks-mise-home-{label}"), OK)?;
    let mut command = fixture.command(&["ok"]);
    for (name, value) in variables {
        match value {
            Some(value) => command.env(name, value),
            None => command.env_remove(name),
        };
    }
    let output = command.output()?;
    assert!(output.status.success(), "{label}: {}", stderr(&output));
    let seen = fixture
        .log("env")
        .lines()
        .find_map(|line| line.strip_prefix("MISE_CARGO_HOME=").map(str::to_owned))
        .unwrap_or_default();
    Ok((fixture, seen))
}

fn user_cargo(fixture: &Fixture) -> PathBuf {
    fixture.tools.root().join("home/.cargo")
}

fn text(path: &Path) -> Result<&str, Box<dyn Error>> {
    Ok(path.to_str().ok_or("path")?)
}

#[test]
fn checks_keep_mise_on_the_cargo_home_of_the_step() -> TestResult {
    let (fixture, seen) = child_cargo_home("none", &[])?;
    assert_eq!(seen, text(&user_cargo(&fixture))?);
    assert!(!user_cargo(&fixture).exists(), "the directory was created");

    let dirs = crate::io::Repo::empty("checks-mise-home-dirs");
    let (cargo, other) = (dirs.root().join("cargo"), dirs.root().join("other"));
    fs::create_dir_all(&cargo)?;
    fs::create_dir_all(&other)?;
    let (cargo, other) = (text(&cargo)?, text(&other)?);
    for (label, variables, expected) in [
        ("cargo", vec![("CARGO_HOME", Some(cargo))], cargo),
        (
            "other",
            vec![
                ("MISE_CARGO_HOME", Some(other)),
                ("CARGO_HOME", Some(cargo)),
            ],
            other,
        ),
        (
            "empty-mise",
            vec![("MISE_CARGO_HOME", Some("")), ("CARGO_HOME", Some(cargo))],
            cargo,
        ),
    ] {
        assert_eq!(child_cargo_home(label, &variables)?.1, expected, "{label}");
    }
    let empty = [("MISE_CARGO_HOME", Some("")), ("CARGO_HOME", Some(""))];
    let (fixture, seen) = child_cargo_home("empty-both", &empty)?;
    assert_eq!(seen, text(&user_cargo(&fixture))?);
    let unrelated = [("RUSTUP_HOME", Some("")), ("MISE_DATA_DIR", Some(""))];
    child_cargo_home("empty-data", &unrelated)?;
    Ok(())
}

#[test]
fn checks_refuse_a_registry_token_under_every_cargo_home() -> TestResult {
    for (label, at, file, reason) in [
        (
            "mise-file",
            "other",
            "credentials.toml",
            "holds registry credentials",
        ),
        (
            "mise-config",
            "other",
            "config.toml",
            "holds a registry token",
        ),
        (
            "cargo",
            "cargo",
            "credentials.toml",
            "holds registry credentials",
        ),
        (
            "user",
            "user",
            "credentials.toml",
            "holds registry credentials",
        ),
    ] {
        let fixture = Fixture::new(&format!("checks-mise-token-{label}"), OK)?;
        let tools = fixture.tools.root();
        let home = |name: &str| match name {
            "user" => user_cargo(&fixture),
            name => tools.join(name),
        };
        for name in ["other", "cargo", "user"] {
            fs::create_dir_all(home(name))?;
        }
        fs::write(home(at).join(file), "[registry]\ntoken = \"abc\"\n")?;
        let output = fixture
            .command(&["ok"])
            .env("MISE_CARGO_HOME", home("other"))
            .env("CARGO_HOME", home("cargo"))
            .output()?;
        refused(&fixture, &output, reason);
    }
    let named = "[[check]]\nname = \"ok\"\nrun = [\"probe\"]\nenv = [\"MISE_CARGO_HOME\"]\n";
    let fixture = Fixture::new("checks-mise-home-named", named)?;
    refused(&fixture, &fixture.run(&["ok"])?, "MISE_CARGO_HOME");
    Ok(())
}

#[test]
fn checks_refuse_a_tool_home_the_checkout_could_supply() -> TestResult {
    for name in [
        "HOME",
        "CARGO_HOME",
        "MISE_CARGO_HOME",
        "RUSTUP_HOME",
        "MISE_DATA_DIR",
    ] {
        let fixture = Fixture::new(&format!("checks-relative-{name}"), OK)?;
        let output = fixture.command(&["ok"]).env(name, "not-there").output()?;
        refused(
            &fixture,
            &output,
            &format!("{name} is not an absolute path"),
        );
    }
    for (label, home) in [("unset", None), ("empty", Some(""))] {
        let fixture = Fixture::new(&format!("checks-no-home-{label}"), OK)?;
        let mut command = fixture.command(&["ok"]);
        match home {
            Some(value) => command.env("HOME", value),
            None => command.env_remove("HOME"),
        };
        refused(&fixture, &command.output()?, "none of HOME");
    }
    Ok(())
}

const SUPPLIED: &str = "leads into the checkout";

fn refused_home(label: &str, name: &str, at: &dyn Fn(&Path, &Path) -> PathBuf) -> TestResult {
    let fixture = Fixture::new(&format!("checks-inside-{label}"), OK)?;
    let work = fixture.work.root().canonicalize()?;
    let outside = fixture.tools.root().canonicalize()?;
    fs::create_dir_all(work.join("supplied"))?;
    fs::create_dir_all(outside.join("plain"))?;
    let mut command = fixture.command(&["ok"]);
    for variable in [
        "CARGO_HOME",
        "MISE_CARGO_HOME",
        "RUSTUP_HOME",
        "MISE_DATA_DIR",
    ] {
        command.env(variable, outside.join("plain"));
    }
    let output = command.env(name, at(&work, &outside)).output()?;
    refused(&fixture, &output, &format!("{name} {SUPPLIED}"));
    Ok(())
}

fn linked(outside: &Path, target: &Path) -> PathBuf {
    let link = outside.join("link");
    symlink(target, &link).unwrap_or_else(|e| unreachable!("{e}"));
    link
}

#[test]
fn checks_refuse_a_tool_home_inside_the_checkout() -> TestResult {
    for name in [
        "HOME",
        "CARGO_HOME",
        "MISE_CARGO_HOME",
        "RUSTUP_HOME",
        "MISE_DATA_DIR",
    ] {
        refused_home(name, name, &|work, _| work.join("supplied"))?;
    }
    for name in ["MISE_CARGO_HOME", "RUSTUP_HOME"] {
        refused_home(&format!("new-{name}"), name, &|work, _| {
            work.join("new/home")
        })?;
    }
    refused_home("link", "CARGO_HOME", &|work, outside| {
        linked(outside, &work.join("supplied"))
    })?;
    refused_home("dangling", "CARGO_HOME", &|work, outside| {
        linked(outside, &work.join("not-yet")).join("home")
    })?;
    refused_home("climb", "CARGO_HOME", &|_, outside| {
        outside.join("plain/../plain")
    })?;
    let firmlinked = |work: &Path| PathBuf::from(format!("/System/Volumes/Data{}", work.display()));
    let probe = Fixture::new("checks-inside-firmlink-probe", OK)?;
    if firmlinked(&probe.work.root().canonicalize()?).exists() {
        refused_home("firmlink", "CARGO_HOME", &|work, _| {
            firmlinked(work).join("supplied")
        })?;
    }
    Ok(())
}

#[test]
fn checks_refuse_a_tool_home_under_a_differently_cased_checkout() -> TestResult {
    let probe = Fixture::new("checks-inside-case-probe", OK)?;
    let work = probe.work.root().canonicalize()?;
    let cased = |path: &Path| PathBuf::from(text(path).unwrap_or_default().to_uppercase());
    if !cased(&work).exists() {
        return Ok(());
    }
    refused_home("case", "CARGO_HOME", &|work, _| {
        cased(work).join("supplied")
    })
}

#[test]
fn checks_refuse_a_default_under_home_that_leads_into_the_checkout() -> TestResult {
    for (label, default, name) in [
        ("cargo", ".cargo", "HOME"),
        ("second", ".rustup", "RUSTUP_HOME"),
    ] {
        let fixture = Fixture::new(&format!("checks-inside-default-{label}"), OK)?;
        let supplied = fixture.work.root().join("supplied");
        fs::create_dir_all(&supplied)?;
        symlink(&supplied, fixture.tools.root().join("home").join(default))?;
        refused(
            &fixture,
            &fixture.run(&["ok"])?,
            &format!("{name} {SUPPLIED}"),
        );
    }
    Ok(())
}

#[test]
fn checks_pass_on_a_cargo_home_that_does_not_exist_yet() -> TestResult {
    let dirs = crate::io::Repo::empty("checks-mise-home-new");
    let new = dirs.root().canonicalize()?.join("new/cargo");
    let new = text(&new)?;
    let (_, seen) = child_cargo_home("new", &[("CARGO_HOME", Some(new))])?;
    assert_eq!(seen, new);
    Ok(())
}
