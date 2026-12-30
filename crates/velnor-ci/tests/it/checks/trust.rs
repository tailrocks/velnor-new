// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::process::Command;

use super::{Fixture, OK, TestResult, head, refused, spec, stderr};

#[test]
fn checks_refuse_a_base_that_cannot_be_trusted() -> TestResult {
    let fixture = Fixture::with_spec("checks-no-spec", None)?;
    refused(&fixture, &fixture.run(&["ok"])?, "the base commit has no");

    let mut fixture = Fixture::new("checks-base-head", OK)?;
    fixture.base = head(&fixture.work)?;
    refused(&fixture, &fixture.run(&["ok"])?, "--base is HEAD");

    let mut fixture = Fixture::new("checks-base-ref", OK)?;
    "HEAD^1".clone_into(&mut fixture.base);
    refused(&fixture, &fixture.run(&["ok"])?, "full commit SHA");

    let mut fixture = Fixture::new("checks-base-side", OK)?;
    let main = head(&fixture.work)?;
    fixture
        .work
        .git(&["checkout", "--quiet", "-b", "side", &fixture.base]);
    fixture.work.write("side.txt", "side\n");
    fixture.work.commit();
    fixture.base = head(&fixture.work)?;
    fixture.work.git(&["checkout", "--quiet", &main]);
    refused(&fixture, &fixture.run(&["ok"])?, "not an ancestor");
    Ok(())
}

#[test]
fn checks_refuse_to_run_where_a_credential_could_be_read() -> TestResult {
    const SECRET: &str = "s3cr3t-value";
    for variable in [
        "GITHUB_TOKEN",
        "ACTIONS_ID_TOKEN_REQUEST_TOKEN",
        "ACTIONS_RUNTIME_TOKEN",
        "CARGO_REGISTRIES_X_TOKEN",
        "VELNOR_SOURCES_SIGNING_KEY",
        "API_KEY",
        "PGPASSWORD",
        "DOCKER_AUTH_CONFIG",
    ] {
        let fixture = Fixture::new(&format!("checks-env-{variable}"), OK)?;
        let output = fixture.command(&["ok"]).env(variable, SECRET).output()?;
        refused(&fixture, &output, variable);
        assert!(!stderr(&output).contains(SECRET), "{variable}");
    }
    for (label, file) in [
        ("toml", ".cargo/credentials.toml"),
        ("legacy", ".cargo/credentials"),
    ] {
        let fixture = Fixture::new(&format!("checks-cargo-{label}"), OK)?;
        let path = fixture.tools.root().join("home").join(file);
        fs::create_dir_all(path.parent().ok_or("parent")?)?;
        fs::write(path, "token")?;
        refused(&fixture, &fixture.run(&["ok"])?, "registry credentials");
    }
    let fixture = Fixture::new("checks-cargo-config", OK)?;
    let config = fixture.tools.root().join("home/.cargo/config.toml");
    fs::create_dir_all(config.parent().ok_or("parent")?)?;
    fs::write(&config, "[registries.acme]\ntoken = \"abc\"\n")?;
    refused(&fixture, &fixture.run(&["ok"])?, "holds a registry token");
    let fixture = Fixture::new("checks-env-proxy", OK)?;
    let proxy = format!("http://user:{SECRET}@proxy.invalid:3128");
    let output = fixture
        .command(&["ok"])
        .env("https_proxy", &proxy)
        .output()?;
    refused(&fixture, &output, "https_proxy");
    assert!(!stderr(&output).contains(SECRET));
    let remote = format!("https://x-access-token:{SECRET}@github.com/a/b");
    for (label, key, value) in [
        (
            "header",
            "http.https://github.com/.extraheader",
            "AUTHORIZATION: basic x",
        ),
        ("url", "remote.origin.url", remote.as_str()),
        ("user", "remote.origin.url", "https://abc@github.com/a/b"),
        ("ssh-command", "core.sshCommand", "ssh -i /tmp/key"),
        ("helper", "credential.helper", "store"),
    ] {
        let fixture = Fixture::new(&format!("checks-git-{label}"), OK)?;
        fixture.work.git(&["config", key, value]);
        refused(&fixture, &fixture.run(&["ok"])?, "holds a credential");
    }
    Ok(())
}

#[test]
fn checks_take_in_actions_only_the_base_the_event_names() -> TestResult {
    let pull = |sha: &str| format!("{{\"pull_request\":{{\"base\":{{\"sha\":\"{sha}\"}}}}}}");
    let queue = |sha: &str| format!("{{\"merge_group\":{{\"base_sha\":\"{sha}\"}}}}");
    let push = |sha: &str| {
        format!("{{\"before\":\"{sha}\",\"repository\":{{\"default_branch\":\"main\"}}}}")
    };
    let other = "0".repeat(40);
    let fixture = Fixture::new("checks-event", OK)?;
    let base = fixture.base.clone();
    let rows = [
        ("pull_request", pull(&base), "refs/pull/1/merge", true),
        ("pull_request", pull(&other), "refs/pull/1/merge", false),
        ("merge_group", queue(&base), "refs/heads/queue", true),
        ("push", push(&base), "refs/heads/main", true),
        ("push", push(&base), "refs/heads/topic", false),
        ("workflow_dispatch", pull(&base), "refs/heads/main", false),
    ];
    let payload = fixture.tools.root().join("event.json");
    for (event, body, reference, trusted) in rows {
        fs::write(&payload, body)?;
        fs::remove_file(fixture.tools.root().join("log/args")).ok();
        let output = fixture
            .command(&["ok"])
            .env("GITHUB_ACTIONS", "true")
            .env("GITHUB_EVENT_NAME", event)
            .env("GITHUB_EVENT_PATH", &payload)
            .env("GITHUB_REF", reference)
            .output()?;
        if trusted {
            assert!(output.status.success(), "{event}: {}", stderr(&output));
        } else {
            refused(&fixture, &output, "is not the trusted base");
        }
    }
    Ok(())
}

#[test]
fn checks_refuse_a_change_that_replaces_the_declared_command() -> TestResult {
    let checks = "[[check]]\nname = \"deny\"\nrun = [\"cargo\", \"deny\", \"check\"]\n";
    for (label, file, text, reason) in [
        (
            "alias",
            ".cargo/config.toml",
            "[alias]\ndeny = \"version\"\n",
            "Cargo alias",
        ),
        (
            "toolchain",
            "rust-toolchain.toml",
            "[toolchain]\npath = \"tc\"\n",
            "toolchain path",
        ),
    ] {
        let fixture = Fixture::new(&format!("checks-override-{label}"), checks)?;
        fixture.fake_cargo("ran", 0)?;
        fixture.work.write(file, text);
        fixture.work.commit();
        let output = fixture.run(&["deny"])?;
        refused(&fixture, &output, reason);
        assert!(!stderr(&output).contains("ran\n"), "{label}");
    }
    Ok(())
}

#[test]
fn checks_read_the_base_spec_past_a_replaced_object() -> TestResult {
    let fixture = Fixture::new("checks-replaced", OK)?;
    let forged = spec("[[check]]\nname = \"ok\"\nrun = [\"probe\", \"forged\"]\n");
    fixture.work.write_unstaged("forged.toml", &forged);
    let object = |arguments: &[&str]| -> Result<String, Box<dyn std::error::Error>> {
        let output = Command::new("git")
            .arg("-C")
            .arg(fixture.work.root())
            .args(arguments)
            .output()?;
        assert!(output.status.success(), "{output:?}");
        Ok(String::from_utf8(output.stdout)?.trim().to_owned())
    };
    let blob = format!("{}:.velnor/checks.toml", fixture.base);
    let original = object(&["rev-parse", &blob])?;
    let replacement = object(&["hash-object", "-w", "forged.toml"])?;
    object(&["replace", &original, &replacement])?;
    assert!(object(&["cat-file", "blob", &blob])?.contains("forged"));
    let output = fixture.run(&["ok"])?;
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(fixture.log("args"), "ran-ok\n");
    Ok(())
}

#[test]
fn checks_refuse_every_form_of_a_stored_registry_token() -> TestResult {
    let deep: Vec<(String, String)> = (0..10)
        .map(|level| {
            let name = if level == 0 {
                "config.toml".to_owned()
            } else {
                format!("level-{level}.toml")
            };
            (name, format!("include = [\"level-{}.toml\"]\n", level + 1))
        })
        .collect();
    let one = |text: &str| vec![("config.toml".to_owned(), text.to_owned())];
    for (label, files, reason) in [
        (
            "default-registry",
            one("[registry]\ntoken = \"abc\"\n"),
            "holds a registry token",
        ),
        (
            "secret-key",
            one("[registries.acme]\nsecret-key = \"abc\"\n"),
            "holds a registry token",
        ),
        ("include-depth", deep, "include chain is deeper"),
    ] {
        let fixture = Fixture::new(&format!("checks-token-{label}"), OK)?;
        let cargo = fixture.tools.root().join("home/.cargo");
        fs::create_dir_all(&cargo)?;
        for (name, text) in files {
            fs::write(cargo.join(name), text)?;
        }
        refused(&fixture, &fixture.run(&["ok"])?, reason);
    }
    Ok(())
}
