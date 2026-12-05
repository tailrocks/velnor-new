// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use clap::Parser;
use velnor_local::cli::{Cli, EnvironmentArgs, RunnerMode};
use velnor_local::io::env::Environment;

use crate::fake_docker::FakeDocker;
use crate::support::temp_dir;

fn plain(dir: &std::path::Path) -> EnvironmentArgs {
    EnvironmentArgs {
        dir: dir.to_path_buf(),
        runners: 1,
        fork_runners: 0,
        default_branch: "main".to_owned(),
        runner: RunnerMode::Plain,
        velnor_host: Some("velnor-host".into()),
        policy: None,
        label: Vec::new(),
        ..EnvironmentArgs::default()
    }
}

#[test]
fn extra_labels_follow_the_built_in_ones_without_duplicates() {
    let built_in = velnor_local::jit::labels(&[]);
    let extra = |labels: &[&str]| {
        let labels: Vec<String> = labels.iter().map(|label| (*label).to_owned()).collect();
        velnor_local::jit::labels(&labels)
    };
    assert_eq!(
        extra(&["ubuntu-26.04-scale-set", "ci-fast"]),
        format!("{built_in},ubuntu-26.04-scale-set,ci-fast")
    );
    assert_eq!(extra(&["ubuntu-26.04"]), built_in);
    assert_eq!(extra(&["a", "a", "ubuntu-26.04"]), format!("{built_in},a"));
}

#[test]
fn the_built_in_labels_are_the_26_04_pair() {
    assert_eq!(
        velnor_local::jit::labels(&[]),
        "ubuntu-26.04,ubuntu-26.04-arm"
    );
}

fn retired() -> Vec<String> {
    ["latest", "24.04", "22.04-arm", "20.04", "18.04"]
        .map(|suffix| format!("ubuntu-{suffix}"))
        .to_vec()
}

fn recommendation(label: &str) -> &'static str {
    if label.to_ascii_lowercase().ends_with("-arm") {
        "use \"ubuntu-26.04-arm\""
    } else {
        "use \"ubuntu-26.04\""
    }
}

fn refusal(argv: &[&str]) -> Result<String, String> {
    match Cli::try_parse_from(argv) {
        Ok(parsed) => Err(format!("accepted: {parsed:?}")),
        Err(error) => Ok(error.to_string()),
    }
}

#[test]
fn up_refuses_a_retired_label_naming_the_exact_recommendation() -> Result<(), String> {
    for label in retired() {
        let message = refusal(&[
            "velnor-local",
            "up",
            "--dir",
            "s",
            "--repo",
            "r",
            "--label",
            &label,
        ])?;
        assert!(message.contains(&label), "{message}");
        assert!(message.contains(recommendation(&label)), "{message}");
        let other = if label.ends_with("-arm") {
            "use \"ubuntu-26.04\""
        } else {
            "use \"ubuntu-26.04-arm\""
        };
        assert!(!message.contains(other), "{message}");
    }
    Ok(())
}

#[test]
fn up_refuses_a_retired_label_inside_a_comma_list() -> Result<(), String> {
    let list = format!("ci-fast,ubuntu-{}-arm", "22.04");
    let message = refusal(&[
        "velnor-local",
        "up",
        "--dir",
        "s",
        "--repo",
        "r",
        "--label",
        &list,
    ])?;
    assert!(
        message.contains(&format!("ubuntu-{}-arm", "22.04")),
        "{message}"
    );
    assert!(message.contains("use \"ubuntu-26.04-arm\""), "{message}");
    Ok(())
}

#[test]
fn supervise_refuses_a_retired_label_naming_the_exact_recommendation() -> Result<(), String> {
    for label in retired() {
        let message = refusal(&["velnor-local", "supervise", "--dir", "s", "--label", &label])?;
        assert!(message.contains(&label), "{message}");
        assert!(message.contains(recommendation(&label)), "{message}");
    }
    Ok(())
}

#[test]
fn the_same_argv_parses_with_an_ordinary_or_a_26_04_scale_set_label() {
    for label in ["ci-fast", "ubuntu-26.04-scale-set"] {
        for argv in [
            vec![
                "velnor-local",
                "up",
                "--dir",
                "s",
                "--repo",
                "r",
                "--label",
                label,
            ],
            vec!["velnor-local", "supervise", "--dir", "s", "--label", label],
        ] {
            let parsed = Cli::try_parse_from(&argv);
            assert!(parsed.is_ok(), "{argv:?}: {parsed:?}");
        }
    }
    let list = ["velnor-local", "up", "--dir", "s", "--repo", "r", "--label"];
    let parsed = Cli::try_parse_from(list.into_iter().chain(["ci-fast,ubuntu-26.04-scale-set"]));
    assert!(parsed.is_ok(), "{parsed:?}");
}

#[tokio::test]
async fn a_plain_runner_registers_the_extra_labels() {
    let built_in = velnor_local::jit::labels(&[]);
    let dir = temp_dir("environment-labels");
    let docker = FakeDocker::default();
    let env = Environment::at(&dir, &docker)
        .await
        .unwrap_or_else(|e| unreachable!("{e}"))
        .with_labels(&["ubuntu-26.04-scale-set".to_owned()]);
    let args = plain(&dir);
    assert!(env.up(&dir, &args).await.is_err());
    let registrations: Vec<String> = docker
        .started()
        .iter()
        .filter(|call| call.iter().any(|arg| arg.contains("config.sh")))
        .map(|call| call.join(" "))
        .collect();
    assert_eq!(registrations.len(), 1, "{registrations:?}");
    assert!(
        registrations[0].contains(&format!("--labels {built_in},ubuntu-26.04-scale-set &&")),
        "{registrations:?}"
    );
}

async fn api_stub_command(name: &str, asked: bool) -> String {
    let dir = temp_dir(name);
    let docker = FakeDocker::default();
    let env = Environment::at(&dir, &docker)
        .await
        .unwrap_or_else(|e| unreachable!("{e}"));
    let args = EnvironmentArgs {
        job_cache_admin: asked,
        ..plain(&dir)
    };
    assert!(env.up(&dir, &args).await.is_err());
    let stubs: Vec<String> = docker
        .started()
        .iter()
        .filter(|call| call.iter().any(|arg| arg == "api-stub"))
        .map(|call| call.join(" "))
        .collect();
    assert_eq!(stubs.len(), 1, "{stubs:?}");
    stubs[0].clone()
}

#[tokio::test]
async fn the_api_stub_verifies_job_grants_with_the_token_key_the_cache_server_uses() {
    let stub = api_stub_command("environment-job-grants", false).await;
    assert!(stub.contains("--token-key /keys/token.pub.der"), "{stub}");
    assert!(stub.contains("/keys/token.pub.der:ro"), "{stub}");
    assert!(!stub.contains("--job-cache-admin"), "{stub}");
}

#[tokio::test]
async fn the_override_reaches_the_api_stub_only_when_asked() {
    let stub = api_stub_command("environment-job-cache-admin", true).await;
    assert!(stub.contains("--job-cache-admin"), "{stub}");
}

#[tokio::test]
async fn the_api_stub_reads_the_driver_ledger_from_the_authority_folder_read_only() {
    let stub = api_stub_command("environment-ledger", false).await;
    assert!(stub.contains("--ledger /authority"), "{stub}");
    assert!(stub.contains("/authority:/authority:ro"), "{stub}");
}
