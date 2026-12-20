// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value;
use velnor_gen::expected_files;
use velnor_render::{
    RenderedJob, RenderedStep, Rule, Value as Field, check_oci_image_boundary,
};

use crate::facts::TestResult;
use crate::image_runner_gate::repin;
use crate::image_workflow::{SAMPLES, edited, image, jobs, rendered, step_named, steps};

const PULL: &str = "Log in to docker.io to pull";
const BUILDX: &str = "docker/setup-buildx-action";
const LOGIN: &str = "docker/login-action";
const TABLE: &str =
    "\n[image.docker_hub_pull]\nusername = \"vars.PULL_USERNAME\"\ntoken = \"secrets.PULL_TOKEN\"\n";
const READS_THE_TABLE: &str = "0.1.139";
const HUB_ENTRY: &str =
    "host = \"docker.io\"\nrepository = \"acme/plain-svc\"\nusername = \"secrets.DOCKERHUB_USERNAME\"\ntoken = \"secrets.DOCKERHUB_TOKEN\"\n";
const GHCR_ENTRY: &str = "host = \"ghcr.io\"\nrepository = \"acme/plain-svc\"\n";
const BUILD_POOL: &str = "runner = \"ubuntu-26.04-scale-set\"\n";
const LOGIN_PIN: &str = "docker/login-action@8aa5831fb8d48d8f76594c7ddde61ae58019f550";
const BUILD_PIN: &str = "docker/build-push-action@c3c9e263c25d99ce0380d002d59b67737d91b0dc";
const GUARD: &str = "${{ env.VELNOR_HUB_PULL_TOKEN != '' }}";
const USER: &str = "${{ vars.PULL_USERNAME }}";
const TOKEN: &str = "${{ secrets.PULL_TOKEN }}";
const PUSH_TOKEN: &str = "${{ secrets.DOCKERHUB_TOKEN }}";

fn generated(change: impl FnOnce(String) -> String) -> Result<Value, Box<dyn std::error::Error>> {
    let mut view = edited("image-plain", change)?;
    repin(&mut view, READS_THE_TABLE)?;
    image(&view)
}

fn with_pull() -> Result<Value, Box<dyn std::error::Error>> {
    generated(|text| format!("{text}{TABLE}"))
}

fn position(job: &Value, action: &str) -> Option<usize> {
    steps(job).iter().position(|step| {
        step["uses"]
            .as_str()
            .is_some_and(|uses| uses.starts_with(action))
    })
}

fn table(username: &str, token: &str) -> String {
    format!("\n[image.docker_hub_pull]\nusername = \"{username}\"\ntoken = \"{token}\"\n")
}

fn refusal(change: impl FnOnce(String) -> String) -> Result<String, Box<dyn std::error::Error>> {
    match generated(change) {
        Ok(_) => Err("generation accepted the config".into()),
        Err(error) => Ok(error.to_string()),
    }
}

#[test]
fn every_registry_login_comes_before_buildx_pulls_its_image() -> TestResult {
    let mut logged_in = 0;
    for name in SAMPLES {
        for (id, job) in jobs(&rendered(name)?)? {
            let (Some(login), Some(buildx)) = (position(job, LOGIN), position(job, BUILDX)) else {
                continue;
            };
            assert!(login < buildx, "{name} {id}: login {login}, buildx {buildx}");
            logged_in += 1;
        }
    }
    assert!(logged_in > 0);
    Ok(())
}

#[test]
fn the_jobs_that_only_build_log_in_with_the_pull_token_alone() -> TestResult {
    let workflow = with_pull()?;
    let mut checked = Vec::new();
    for (id, job) in jobs(&workflow)? {
        if job.get("environment").is_some() || position(job, BUILDX).is_none() {
            continue;
        }
        let login = step_named(job, PULL)?;
        assert_eq!(login["if"], "${{ env.VELNOR_HUB_PULL_TOKEN != '' }}", "{id}");
        assert_eq!(login["env"]["VELNOR_HUB_PULL_TOKEN"], "${{ secrets.PULL_TOKEN }}", "{id}");
        assert_eq!(login["with"]["username"], "${{ vars.PULL_USERNAME }}", "{id}");
        assert_eq!(login["with"]["password"], "${{ secrets.PULL_TOKEN }}", "{id}");
        assert!(position(job, LOGIN) < position(job, BUILDX), "{id}");
        assert!(!job.to_string().contains("DOCKERHUB_TOKEN"), "{id}");
        checked.push(id.as_str());
    }
    assert!(checked.iter().any(|id| id.ends_with("-check")), "{checked:?}");
    Ok(())
}

#[test]
fn a_job_that_pushes_to_docker_hub_keeps_its_push_login() -> TestResult {
    let mut pushing = 0;
    for (id, job) in jobs(&with_pull()?)? {
        if job.get("environment").is_none() {
            continue;
        }
        assert!(!job.to_string().contains("PULL_TOKEN"), "{id}");
        if id.ends_with("-advance") || id.ends_with("-promote") {
            let login = step_named(job, "Log in to docker.io")?;
            assert_eq!(login["with"]["password"], PUSH_TOKEN, "{id}");
            pushing += 1;
        }
    }
    assert!(pushing > 0);
    Ok(())
}

#[test]
fn without_a_pull_credential_the_jobs_that_only_build_hold_none() -> TestResult {
    for name in SAMPLES {
        for (id, job) in jobs(&rendered(name)?)? {
            if job.get("environment").is_none() {
                assert_eq!(position(job, LOGIN), None, "{name} {id}");
            }
        }
    }
    Ok(())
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
    let check = &workflow["jobs"]["image-plain-svc-check"];
    let login = step_named(check, PULL)?;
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

fn pull_login(username: &str, token: &str) -> RenderedStep {
    RenderedStep {
        name: "pull login".to_owned(),
        uses: Some(LOGIN_PIN.to_owned()),
        condition: Some(GUARD.to_owned()),
        env: vec![(
            "VELNOR_HUB_PULL_TOKEN".to_owned(),
            Field::Expr(token.to_owned()),
        )],
        with: vec![
            ("username".to_owned(), Field::Expr(username.to_owned())),
            ("password".to_owned(), Field::Expr(token.to_owned())),
        ],
        ..RenderedStep::generated()
    }
}

fn build_step() -> RenderedStep {
    RenderedStep {
        name: "build".to_owned(),
        uses: Some(BUILD_PIN.to_owned()),
        with: vec![("push".to_owned(), Field::Bool(false))],
        ..RenderedStep::generated()
    }
}

fn refused_steps(steps: Vec<RenderedStep>) -> Vec<usize> {
    let job = RenderedJob {
        id: "image-x-oci".to_owned(),
        permissions: vec![("contents".to_owned(), "read".to_owned())],
        steps,
        ..RenderedJob::default()
    };
    check_oci_image_boundary(&[job])
        .into_iter()
        .filter(|violation| matches!(violation.rule, Rule::ImageBoundary(_)))
        .map(|violation| violation.step)
        .collect()
}

#[test]
fn a_build_job_may_hold_the_pull_login_and_nothing_like_it() {
    assert_eq!(
        refused_steps(vec![pull_login(USER, TOKEN), build_step()]),
        Vec::<usize>::new()
    );

    let mut always = pull_login(USER, TOKEN);
    always.condition = Some("${{ always() }}".to_owned());
    let mut other_password = pull_login(USER, TOKEN);
    other_password.with[1].1 = Field::Expr("${{ secrets.OTHER_PULL_TOKEN }}".to_owned());
    let mut more_env = pull_login(USER, TOKEN);
    more_env
        .env
        .push(("OTHER".to_owned(), Field::Expr(PUSH_TOKEN.to_owned())));
    for (case, login) in [
        ("another guard", always),
        ("another password", other_password),
        ("another variable", more_env),
        ("a literal username", pull_login("acme", TOKEN)),
        ("a token as username", pull_login(PUSH_TOKEN, TOKEN)),
        ("a push token", pull_login(USER, PUSH_TOKEN)),
    ] {
        assert!(
            refused_steps(vec![login, build_step()]).contains(&0),
            "{case}"
        );
    }
    let late = refused_steps(vec![build_step(), pull_login(USER, TOKEN)]);
    assert!(late.contains(&1), "a login after the build: {late:?}");
}

#[test]
fn a_pull_login_does_not_narrow_the_labels_the_build_pool_may_have() -> TestResult {
    let workflow = generated(|text| {
        format!("{}{TABLE}", text.replace(BUILD_POOL, "runner = \"velnor-box\"\n"))
    })?;
    let check = &workflow["jobs"]["image-plain-svc-check"];
    step_named(check, PULL)?;
    let runs_on = check["runs-on"].to_string();
    assert!(runs_on.contains("velnor-box"), "{runs_on}");
    Ok(())
}

#[test]
fn a_pinned_image_build_logs_in_with_the_pull_token() -> TestResult {
    let pin = format!(
        "[image.pinned]\nsource_sha = \"{}\"\ncheckout_sha = \"{}\"\ntree_sha = \"{}\"\npull_request = 192\nimage_run = 123\nci_run = 124\nartifact_id = 125\nartifact_sha256 = \"{}\"\nbinary_sha256 = \"{}\"\n\n[[image.registry]]",
        "1".repeat(40),
        "2".repeat(40),
        "3".repeat(40),
        "a".repeat(64),
        "b".repeat(64)
    );
    let workflow = generated(|text| {
        let text = text
            .replace("attestations = false", "attestations = true")
            .replace("[[image.registry]]", &pin);
        format!("{text}{TABLE}")
    })?;
    let job = &workflow["jobs"]["image-plain-svc-pinned-oci"];
    assert!(job.get("environment").is_none());
    let login = step_named(job, PULL)?;
    assert_eq!(login["with"]["password"], TOKEN);
    assert!(position(job, LOGIN) < position(job, BUILDX));
    assert!(!job.to_string().contains("DOCKERHUB_TOKEN"));
    Ok(())
}

#[test]
fn an_image_that_pushes_only_to_ghcr_logs_in_to_docker_hub_to_pull() -> TestResult {
    let workflow = generated(|text| format!("{}{TABLE}", text.replace(HUB_ENTRY, GHCR_ENTRY)))?;
    let mut credentialed = 0;
    for (id, job) in jobs(&workflow)? {
        if position(job, BUILDX).is_none() {
            continue;
        }
        step_named(job, PULL)?;
        assert!(position(job, LOGIN) < position(job, BUILDX), "{id}");
        credentialed += usize::from(job.get("environment").is_some());
    }
    assert!(credentialed > 0);
    Ok(())
}

#[test]
fn a_pin_that_cannot_read_the_pull_table_is_refused() -> TestResult {
    let view = edited("image-plain", |text| format!("{text}{TABLE}"))?;
    let Err(error) = image(&view) else {
        return Err("generation accepted the table".into());
    };
    assert!(error.to_string().contains("docker_hub_pull"), "{error}");
    Ok(())
}
