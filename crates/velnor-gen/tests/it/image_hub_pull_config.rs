// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_gen::expected_files;

use crate::facts::TestResult;
use crate::image_hub_pull::{BOTH_POOLS, GHCR_ENTRY, HUB_ENTRY, PULL, TABLE, generated, refusal};
use crate::image_workflow::{edited, step_named};

const BARE_TABLE: &str = "\n[image.docker_hub_pull]\nusername = \"vars.PULL_USERNAME\"\ntoken = \"secrets.PULL_TOKEN\"\n";
const DECLARATION: &str = "runner = { labels = [\"ubuntu-26.04-scale-set\"], ephemeral = true }\n";
const BUILD_POOL: &str = "runner = \"ubuntu-26.04-scale-set\"\n";

fn table(username: &str, token: &str) -> String {
    format!("\n[image.docker_hub_pull]\nusername = \"{username}\"\ntoken = \"{token}\"\n{DECLARATION}")
}

#[test]
fn the_pull_login_refuses_every_other_credential() -> TestResult {
    for token in [
        "secrets.DOCKERHUB_TOKEN",
        "secrets.dockerhub_token",
        "secrets.NPM_TOKEN",
        "secrets.DEPS_APP_PRIVATE_KEY",
        "secrets.RELEASE_APP_PRIVATE_KEY",
        "vars.PULL_TOKEN",
    ] {
        let message = refusal(|text| format!("{text}{}", table("vars.PULL_USERNAME", token)))?;
        assert!(message.contains("image.docker_hub_pull.token"), "{token}: {message}");
    }
    for username in [
        "secrets.DOCKERHUB_TOKEN",
        "secrets.DEPS_APP_PRIVATE_KEY",
        "secrets.NPM_TOKEN",
    ] {
        let message = refusal(|text| format!("{text}{}", table(username, "secrets.PULL_TOKEN")))?;
        assert!(message.contains("image.docker_hub_pull.username"), "{username}: {message}");
    }
    Ok(())
}

#[test]
fn the_pull_login_may_share_the_account_name_of_the_push_login() -> TestResult {
    let shared = table("secrets.DOCKERHUB_USERNAME", "secrets.dockerhub_pull_token");
    let workflow = generated(|text| format!("{text}{shared}"))?;
    let oci = &workflow["jobs"]["image-plain-svc-oci"];
    let login = step_named(oci, PULL)?;
    assert_eq!(login["with"]["username"], "${{ secrets.DOCKERHUB_USERNAME }}");
    assert_eq!(login["with"]["password"], "${{ secrets.dockerhub_pull_token }}");
    Ok(())
}

#[test]
fn no_other_credential_may_take_a_name_the_pull_login_accepts() -> TestResult {
    for (key, line, name) in [
        ("username", "username = \"secrets.DOCKERHUB_USERNAME\"", "secrets.HUB_PULL_TOKEN"),
        ("username", "username = \"secrets.DOCKERHUB_USERNAME\"", "secrets.hub_pull_token"),
        ("token", "token = \"secrets.DOCKERHUB_TOKEN\"", "secrets.HUB_PULL_TOKEN"),
        ("token", "token = \"secrets.DOCKERHUB_TOKEN\"", "secrets.hub_username"),
    ] {
        let declared = format!("{key} = \"{name}\"");
        let message = refusal(|text| text.replace(line, &declared))?;
        assert!(message.contains(&format!("image.registry.{key}")), "{name}: {message}");
    }
    for name in ["secrets.DEPS_PULL_TOKEN", "secrets.deps_username"] {
        let view = edited("image-ghcr", |text| {
            text.replace("secrets.VELNOR_DEPS_APP_PRIVATE_KEY", name)
        })?;
        let Err(error) = expected_files(&view) else {
            return Err(format!("generation accepted {name} as the private key").into());
        };
        let message = error.to_string();
        assert!(message.contains("private_sources.private_key"), "{name}: {message}");
    }
    Ok(())
}

fn plain_on(pool: &str, tail: &str) -> impl FnOnce(String) -> String {
    let runner = format!("runner = \"{pool}\"\n");
    let tail = tail.to_owned();
    move |text| format!("{}{tail}", text.replace(BUILD_POOL, &runner))
}

#[test]
fn a_pull_login_does_not_narrow_the_labels_the_build_pool_may_have() -> TestResult {
    let declared = BARE_TABLE.to_owned() + "runner = { labels = [\"velnor-box\"], ephemeral = true }\n";
    let workflow = generated(plain_on("velnor-box", &declared))?;
    let oci = &workflow["jobs"]["image-plain-svc-oci"];
    step_named(oci, PULL)?;
    let runs_on = oci["runs-on"].to_string();
    assert!(runs_on.contains("velnor-box"), "{runs_on}");
    let message = refusal(plain_on("velnor-box", BARE_TABLE))?;
    assert!(message.contains("image.docker_hub_pull.runner") && message.contains("velnor-box"), "{message}");
    Ok(())
}

#[test]
fn a_self_hosted_pool_with_the_pull_login_must_be_declared_one_job_per_runner() -> TestResult {
    for declaration in [
        "",
        "runner = \"ubuntu-26.04-scale-set\"\n",
        "runner = { labels = [\"ubuntu-26.04-scale-set\"] }\n",
        "runner = { labels = [\"ubuntu-26.04-scale-set\"], ephemeral = false }\n",
        "runner = { labels = [\"another-pool\"], ephemeral = true }\n",
    ] {
        let message = refusal(|text| format!("{text}{BARE_TABLE}{declaration}"))?;
        assert!(message.contains("image.docker_hub_pull.runner"), "{declaration:?}: {message}");
    }
    Ok(())
}

#[test]
fn the_publish_pool_is_declared_only_when_it_runs_the_pull_login() -> TestResult {
    generated(|text| format!("{text}{TABLE}"))?;
    let message = refusal(|text| format!("{}{TABLE}", text.replace(HUB_ENTRY, GHCR_ENTRY)))?;
    assert!(
        message.contains("image.docker_hub_pull.runner") && message.contains("ubuntu-26.04-scale-set-publish"),
        "{message}"
    );
    generated(|text| format!("{}{BOTH_POOLS}", text.replace(HUB_ENTRY, GHCR_ENTRY)))?;
    Ok(())
}

#[test]
fn a_hosted_pool_needs_no_declaration_for_the_pull_login() -> TestResult {
    let workflow = generated(|text| {
        let text = text.replace("hosted = false", "hosted = true");
        plain_on("ubuntu-26.04", BARE_TABLE)(text)
    })?;
    step_named(&workflow["jobs"]["image-plain-svc-oci"], PULL)?;
    Ok(())
}

#[test]
fn a_known_hosted_publish_pool_needs_no_declaration_for_the_pull_login() -> TestResult {
    let workflow = generated(|text| {
        let text = text.replace(HUB_ENTRY, GHCR_ENTRY);
        let text = text.replace(
            "publish_runner = \"ubuntu-26.04-scale-set-publish\"\n",
            "publish_runner = \"ubuntu-26.04\"\n",
        );
        format!("{text}{TABLE}")
    })?;
    let jobs = &workflow["jobs"];
    for id in ["image-plain-svc-publish", "image-plain-svc-advance", "image-plain-svc-promote"] {
        assert_eq!(jobs[id]["runs-on"], "ubuntu-26.04", "{id}");
    }
    step_named(&jobs["image-plain-svc-advance"], PULL)?;
    step_named(&jobs["image-plain-svc-promote"], PULL)?;
    Ok(())
}
