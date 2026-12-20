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
const TABLE: &str = "\n[image.docker_hub_pull]\nusername = \"vars.PULL_USERNAME\"\ntoken = \"secrets.PULL_TOKEN\"\nrunner = { labels = [\"ubuntu-26.04-scale-set\"], ephemeral = true }\n";
const BOTH_POOLS: &str = "\n[image.docker_hub_pull]\nusername = \"vars.PULL_USERNAME\"\ntoken = \"secrets.PULL_TOKEN\"\nrunner = { labels = [\"ubuntu-26.04-scale-set\", \"ubuntu-26.04-scale-set-publish\"], ephemeral = true }\n";
const BARE_TABLE: &str = "\n[image.docker_hub_pull]\nusername = \"vars.PULL_USERNAME\"\ntoken = \"secrets.PULL_TOKEN\"\n";
const DECLARATION: &str = "runner = { labels = [\"ubuntu-26.04-scale-set\"], ephemeral = true }\n";
const DIRECT_BUILDKIT: &str = "image=moby/buildkit@sha256:baf6138eb8c37644800c7c913fba051e840ebb9ba13eaf92d92ef9a1712d0b4c";
const MIRRORED_BUILDKIT: &str = "image=mirror.gcr.io/moby/buildkit@sha256:baf6138eb8c37644800c7c913fba051e840ebb9ba13eaf92d92ef9a1712d0b4c";
const MIRROR_CONFIG: &str = "[registry.\"docker.io\"]\n  mirrors = [\"mirror.gcr.io\"]\n";
const DEFAULT_BRANCH: &str = "github.ref == 'refs/heads/main'";
const PUSH_ONLY: &str = "${{ needs.c.outputs.live == 'true' && github.event_name == 'push' && github.ref == 'refs/heads/main' && github.repository == 'a/b' }}";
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
    format!("\n[image.docker_hub_pull]\nusername = \"{username}\"\ntoken = \"{token}\"\n{DECLARATION}")
}

fn refusal(change: impl FnOnce(String) -> String) -> Result<String, Box<dyn std::error::Error>> {
    match generated(change) {
        Ok(_) => Err("generation accepted the config".into()),
        Err(error) => Ok(error.to_string()),
    }
}

fn push_only(condition: &str) -> bool {
    !condition.contains("||")
        && condition
            .trim_start_matches("${{ ")
            .trim_end_matches(" }}")
            .split("&&")
            .any(|term| term.trim() == "github.event_name == 'push'")
}

fn reached_by_a_pull_request(workflow: &Value) -> Result<Vec<(&str, &Value)>, Box<dyn std::error::Error>> {
    let all = jobs(workflow)?;
    let mut skipped: Vec<&str> = Vec::new();
    loop {
        let before = skipped.len();
        for (id, job) in &all {
            let skips = match job["if"].as_str() {
                Some(condition) => push_only(condition),
                None => job["needs"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|need| need.as_str().is_some_and(|need| skipped.contains(&need))),
            };
            if skips && !skipped.contains(&id.as_str()) {
                skipped.push(id.as_str());
            }
        }
        if skipped.len() == before {
            break;
        }
    }
    Ok(all
        .into_iter()
        .filter(|(id, _)| !skipped.contains(&id.as_str()))
        .map(|(id, job)| (id.as_str(), job))
        .collect())
}

fn buildx_inputs(job: &Value) -> Option<&Value> {
    position(job, BUILDX).map(|at| &steps(job)[at]["with"])
}

fn variants() -> Result<Vec<(&'static str, Value)>, Box<dyn std::error::Error>> {
    let mut found = Vec::new();
    for name in SAMPLES {
        found.push((name, rendered(name)?));
    }
    found.push(("docker.io with the table", with_pull()?));
    found.push((
        "ghcr.io with the table",
        generated(|text| format!("{}{BOTH_POOLS}", text.replace(HUB_ENTRY, GHCR_ENTRY)))?,
    ));
    let mut two = edited("image-workspace", |text| {
        let mut images = text.split("\n[[image]]\n");
        let head = images.next().unwrap_or_default().to_owned();
        images.fold(head, |out, one| format!("{out}\n[[image]]\n{one}{TABLE}"))
    })?;
    repin(&mut two, READS_THE_TABLE)?;
    found.push(("two images with the table", image(&two)?));
    Ok(found)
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
fn no_job_that_a_pull_request_reaches_logs_in_to_a_registry() -> TestResult {
    for (name, workflow) in variants()? {
        let mut building = 0;
        for (id, job) in reached_by_a_pull_request(&workflow)? {
            assert_eq!(position(job, LOGIN), None, "{name} {id}");
            let text = job.to_string();
            for credential in ["PULL_TOKEN", "PULL_USERNAME", "DOCKERHUB_"] {
                assert!(!text.contains(credential), "{name} {id}: {credential}");
            }
            building += usize::from(buildx_inputs(job).is_some());
        }
        assert!(building > 0, "{name}");
    }
    Ok(())
}

#[test]
fn every_build_a_pull_request_reaches_pulls_through_the_mirror() -> TestResult {
    for (name, workflow) in variants()? {
        let mut building = 0;
        for (id, job) in reached_by_a_pull_request(&workflow)? {
            if let Some(inputs) = buildx_inputs(job) {
                assert_eq!(inputs["driver-opts"], MIRRORED_BUILDKIT, "{name} {id}");
                assert_eq!(inputs["buildkitd-config-inline"], MIRROR_CONFIG, "{name} {id}");
                building += 1;
            }
        }
        assert!(building > 0, "{name}");
    }
    Ok(())
}

#[test]
fn only_the_jobs_a_pull_request_reaches_pull_through_the_mirror() -> TestResult {
    for (name, workflow) in variants()? {
        let reached: Vec<&str> = reached_by_a_pull_request(&workflow)?.into_iter().map(|(id, _)| id).collect();
        let mut building = 0;
        for (id, job) in jobs(&workflow)? {
            if reached.contains(&id.as_str()) {
                continue;
            }
            if let Some(inputs) = buildx_inputs(job) {
                assert_eq!(inputs["driver-opts"], DIRECT_BUILDKIT, "{name} {id}");
                assert!(inputs.get("buildkitd-config-inline").is_none(), "{name} {id}");
                building += 1;
            }
        }
        assert!(building > 0, "{name}");
    }
    Ok(())
}

#[test]
fn the_jobs_that_build_the_default_branch_log_in_with_the_pull_token_alone() -> TestResult {
    let workflow = with_pull()?;
    let mut checked = Vec::new();
    for (id, job) in jobs(&workflow)? {
        if job.get("environment").is_some() || position(job, LOGIN).is_none() {
            continue;
        }
        let login = step_named(job, PULL)?;
        assert_eq!(login["if"], GUARD, "{id}");
        assert_eq!(login["env"]["VELNOR_HUB_PULL_TOKEN"], TOKEN, "{id}");
        assert_eq!(login["with"]["username"], USER, "{id}");
        assert_eq!(login["with"]["password"], TOKEN, "{id}");
        assert!(position(job, LOGIN) < position(job, BUILDX), "{id}");
        assert!(!job.to_string().contains("DOCKERHUB_TOKEN"), "{id}");
        let condition = job["if"].as_str().unwrap_or_default();
        assert!(push_only(condition) && condition.contains(DEFAULT_BRANCH), "{id}: {condition}");
        checked.push(id.as_str());
    }
    assert!(checked.iter().any(|id| id.ends_with("-oci")), "{checked:?}");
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

fn refused_in(condition: Option<&str>, steps: Vec<RenderedStep>) -> Vec<usize> {
    let job = RenderedJob {
        id: "image-x-oci".to_owned(),
        condition: condition.map(str::to_owned),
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

fn refused_steps(steps: Vec<RenderedStep>) -> Vec<usize> {
    refused_in(Some(PUSH_ONLY), steps)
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
fn the_pull_login_is_refused_in_a_job_that_does_not_require_a_branch_push() {
    for condition in [
        None,
        Some("${{ github.event_name == 'pull_request' }}"),
        Some("${{ github.event_name == 'merge_group' }}"),
        Some("${{ github.event_name == 'push' && github.ref == 'refs/heads/main' || github.event_name == 'merge_group' }}"),
        Some("${{ !(github.event_name == 'push' && github.ref == 'refs/heads/main') }}"),
        Some("${{ github.event_name == 'push' }}"),
        Some("${{ github.ref == 'refs/heads/main' }}"),
        Some("${{ github.event_name != 'push' && github.ref == 'refs/heads/main' }}"),
        Some("${{ github.event_name == 'push' && github.ref == 'refs/tags/v1' }}"),
        Some("${{ github.event_name == 'push' && startsWith(github.ref, 'refs/heads/') }}"),
    ] {
        assert_eq!(
            refused_in(condition, vec![pull_login(USER, TOKEN), build_step()]),
            vec![0],
            "{condition:?}"
        );
    }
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
    assert!(job["if"].as_str().is_some_and(|condition| push_only(condition) && condition.contains(DEFAULT_BRANCH)));
    Ok(())
}

#[test]
fn an_image_that_pushes_only_to_ghcr_logs_in_to_docker_hub_to_pull() -> TestResult {
    let workflow = generated(|text| format!("{}{BOTH_POOLS}", text.replace(HUB_ENTRY, GHCR_ENTRY)))?;
    for kind in ["oci", "publish", "advance", "promote"] {
        let job = &workflow["jobs"][format!("image-plain-svc-{kind}").as_str()];
        if position(job, BUILDX).is_none() {
            assert_eq!(kind, "publish", "{kind} sets up no Buildx");
            continue;
        }
        step_named(job, PULL)?;
        assert!(position(job, LOGIN) < position(job, BUILDX), "{kind}");
    }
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
