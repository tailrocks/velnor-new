// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::error::Error;

use serde_json::Value;
use velnor_gen::{GenerateError, expected_files};
use velnor_model::{RELEASE_WORKFLOW_PATH, RepoPath, RepoView, WORKFLOWS_CONFIG_PATH};
use velnor_render::Rule;
use velnor_rust::{CONFIG_PATH, LOCK_PATH};

use crate::facts::TestResult;
use crate::image_workflow::sample;
use crate::private_sources::private_repo;
use crate::release_fixture::{APP, LOCK, RELEASE_HELPER_FLOOR, release_view};
use crate::yaml_tree::document;

mod moved;
mod run_fence;
mod token_job;
mod token_os;
mod written;

const RUNNER: &str = "ubuntu-26.04-scale-set";
const PUBLISH: &str = "ubuntu-26.04-scale-set-publish";
const FENCED: &str = "${{ (github.event_name != 'workflow_run' || github.event.workflow_run.head_repository.id == github.event.repository.id) && (!startsWith(github.event_name, 'pull_request') || github.event.pull_request.head.repo.full_name == github.repository) && (github.event_name != 'merge_group' || (startsWith(github.ref, 'refs/heads/gh-readonly-queue/') && github.ref == github.event.merge_group.head_ref && github.sha == github.event.merge_group.head_sha)) && 'ubuntu-26.04-scale-set' || 'velnor-refused-public-fork' }}";
const ONLY: &str = "runner = 'ubuntu-26.04-scale-set'\nos = 'linux'\nself_hosted_only = true\n";
const DECLARED: &str = "[[workflow]]\nfile = \"declared\"\nname = \"Declared\"\nrunner = \"ubuntu-26.04-scale-set\"\n\n[workflow.on.pull_request]\ntypes = [\"opened\", \"synchronize\"]\n\n[[workflow.job]]\nid = \"a\"\ntimeout_minutes = 5\npermissions = { contents = \"read\" }\n\n[[workflow.job.step]]\nname = \"Step\"\nrun = \"echo ok\"\n";

fn edit(view: &mut RepoView, path: &RepoPath, from: &str, to: &str) -> Result<(), Box<dyn Error>> {
    let text = String::from_utf8(view.files.remove(path).ok_or("no file")?)?;
    if !text.contains(from) {
        return Err(format!("{path} lacks {from:?}").into());
    }
    view.files
        .insert(path.clone(), text.replacen(from, to, 1).into_bytes());
    Ok(())
}

fn image_repo() -> Result<RepoView, Box<dyn Error>> {
    let mut view = sample("image-private-handoff")?;
    edit(&mut view, &LOCK_PATH, "0.1.132", "0.1.129")?;
    Ok(view)
}

fn self_hosted_image_repo() -> Result<RepoView, Box<dyn Error>> {
    let mut view = image_repo()?;
    edit(
        &mut view,
        &CONFIG_PATH,
        "fork_runner = \"ubuntu-26.04\"\n",
        "self_hosted_only = true\n",
    )?;
    edit(
        &mut view,
        &CONFIG_PATH,
        "runner = \"ubuntu-26.04-scale-set\"\n",
        "runner = \"ubuntu-26.04-scale-set\"\nos = 'linux'\n",
    )?;
    edit(
        &mut view,
        &CONFIG_PATH,
        "control_runner = \"ubuntu-slim\"\n",
        "",
    )?;
    edit(
        &mut view,
        &CONFIG_PATH,
        "[private_sources]\n",
        &format!("[private_sources]\nrunner = '{RUNNER}'\n"),
    )?;
    Ok(view)
}

fn jobs(files: &BTreeMap<RepoPath, String>) -> Result<Vec<(String, Value)>, Box<dyn Error>> {
    let mut jobs = Vec::new();
    for (path, text) in files {
        if !path.as_str().starts_with(".github/workflows/") {
            continue;
        }
        for (id, job) in document(text)?["jobs"].as_object().ok_or("no jobs")? {
            jobs.push((format!("{path} {id}"), job.clone()));
        }
    }
    Ok(jobs)
}

#[test]
fn every_job_names_the_self_hosted_pool_and_no_job_gains_a_skip() -> TestResult {
    let hosted_fallback = jobs(&expected_files(&image_repo()?)?)?;
    let only = jobs(&expected_files(&self_hosted_image_repo()?)?)?;
    assert_eq!(
        hosted_fallback
            .iter()
            .map(|(id, job)| (id, &job["if"], &job["needs"]))
            .collect::<Vec<_>>(),
        only.iter()
            .map(|(id, job)| (id, &job["if"], &job["needs"]))
            .collect::<Vec<_>>(),
    );
    for (id, job) in &only {
        let runs_on = job["runs-on"].as_str().ok_or("no runs-on")?;
        assert!(
            [RUNNER, PUBLISH, FENCED].contains(&runs_on),
            "{id}: {runs_on}"
        );
    }
    let of = |wanted: &str| {
        only.iter()
            .find(|(id, _)| id == wanted)
            .and_then(|(_, job)| job["runs-on"].as_str())
    };
    assert_eq!(of(".github/workflows/ci.yml required"), Some(FENCED));
    for moved in [
        ".github/workflows/image.yml image-exemptions",
        ".github/workflows/image.yml image-gate",
        ".github/workflows/image.yml image-changes",
        ".github/workflows/image.yml image-cluster-svc-authority",
    ] {
        assert_eq!(of(moved), Some(RUNNER), "{moved}");
    }
    Ok(())
}

fn declared(config: &str, workflows: &str) -> Result<RepoView, Box<dyn Error>> {
    let mut repo = private_repo(&["Cargo.toml"], config, "0.1.129")?;
    repo.tracked_paths.insert(WORKFLOWS_CONFIG_PATH);
    repo.files
        .insert(WORKFLOWS_CONFIG_PATH, workflows.as_bytes().to_vec());
    Ok(repo)
}

fn release(extra: &str) -> Result<RepoView, Box<dyn Error>> {
    let binary = format!("[[binaries]]\npackage = \"app\"\nplatforms = [\"linux-x64\"]\n{extra}");
    let mut view = release_view(&[APP], Some(&binary))?;
    view.files.insert(
        CONFIG_PATH,
        format!("full_run = \"off\"\n{ONLY}").into_bytes(),
    );
    view.files
        .insert(LOCK_PATH, LOCK.replace("0.1.81", RELEASE_HELPER_FLOOR).into_bytes());
    Ok(view)
}

#[test]
fn declared_and_release_workflows_follow_the_self_hosted_pool() -> TestResult {
    let files = expected_files(&declared(ONLY, DECLARED)?)?;
    let declared_job = jobs(&files)?
        .into_iter()
        .find(|(id, _)| id == ".github/workflows/declared.yml a")
        .ok_or("no declared job")?
        .1;
    assert_eq!(declared_job["runs-on"], FENCED);

    let mut files = expected_files(&release("")?)?;
    let released = files
        .remove(&RELEASE_WORKFLOW_PATH)
        .ok_or("no release.yml")?;
    for (id, job) in document(&released)?["jobs"].as_object().ok_or("no jobs")? {
        assert_eq!(job["runs-on"], RUNNER, "{id}");
    }
    Ok(())
}

fn refuses_pool(error: &GenerateError, label: &str) -> bool {
    matches!(error, GenerateError::Rules(violations) if violations.iter().any(|violation| {
        violation.rule == Rule::SelfHostedPoolNotX64(label.to_owned())
            || violation.rule == Rule::TokenJobRunnerNotX64(label.to_owned())
    }))
}

fn refused(view: &RepoView) -> Result<GenerateError, Box<dyn Error>> {
    Ok(expected_files(view).err().ok_or("accepted")?)
}

fn hosted_job(view: &RepoView) -> Result<String, Box<dyn Error>> {
    match refused(view)? {
        GenerateError::HostedRunnerRefused { job, .. } => Ok(job),
        other => Err(format!("{other}").into()),
    }
}

#[test]
fn a_github_hosted_larger_runner_is_refused_under_self_hosted_only() -> TestResult {
    let config = "runner = 'ubuntu-26.04-4-cores'\nself_hosted_only = true\n";
    let error = refused(&private_repo(&["Cargo.toml"], config, "0.1.129")?)?.to_string();
    assert!(error.contains("ubuntu-26.04-4-cores"), "{error}");
    Ok(())
}

#[test]
fn a_configuration_that_would_still_use_a_hosted_runner_is_refused() -> TestResult {
    for config in [
        format!("{ONLY}fork_runner = 'ubuntu-26.04'\n"),
        "self_hosted_only = true\n".to_owned(),
        "runner = 'ubuntu-26.04'\nhosted = false\nself_hosted_only = true\n".to_owned(),
        format!("{ONLY}[ci]\nroute_by_job_authority = true\n"),
    ] {
        let error = refused(&private_repo(&["Cargo.toml"], &config, "0.1.129")?)?.to_string();
        assert!(
            error.contains("self_hosted_only = true"),
            "{config}: {error}"
        );
    }
    let mut hosted_producer = self_hosted_image_repo()?;
    edit(
        &mut hosted_producer,
        &CONFIG_PATH,
        &format!("runner = '{RUNNER}'\n"),
        "",
    )?;
    assert_eq!(hosted_job(&hosted_producer)?, "private-sources");
    let mut hosted_gate = self_hosted_image_repo()?;
    edit(
        &mut hosted_gate,
        &CONFIG_PATH,
        "publish_runner",
        "control_runner = \"ubuntu-slim\"\npublish_runner",
    )?;
    assert!(matches!(
        refused(&hosted_gate)?,
        GenerateError::HostedLabelWritten {
            key: "image.control_runner",
            ..
        }
    ));
    let hosted_workflow = DECLARED.replace(
        "runner = \"ubuntu-26.04-scale-set\"\n",
        "runner = \"ubuntu-26.04\"\nhosted = true\n",
    );
    assert!(matches!(
        refused(&declared(ONLY, &hosted_workflow)?)?,
        GenerateError::Workflows(_)
    ));
    assert_eq!(hosted_job(&release("attest = true\n")?)?, "sums-app");
    let written_fork = DECLARED.replace(
        "name = \"Declared\"\n",
        "name = \"Declared\"\nfork_runner = \"ubuntu-26.04\"\n",
    );
    assert!(matches!(
        refused(&declared(ONLY, &written_fork)?)?,
        GenerateError::Workflows(_)
    ));
    assert!(matches!(
        refused(&private_repo(&["Cargo.toml"], ONLY, "0.1.127")?)?,
        GenerateError::ConfigKeyHelperTooOld {
            key: "self_hosted_only",
            first: (0, 1, 129),
            ..
        }
    ));
    Ok(())
}

const CUSTOM: &str = "acme-large";
const CREDENTIALS: &str = "ubuntu-x64-26.04-scale-set-credentials";

#[test]
fn a_label_declared_hosted_is_refused_however_it_is_spelled() -> TestResult {
    let group = format!(
        "[[test_groups]]\nname = 'slow'\nfilter = 'test(~slow)'\nrunner = '{CUSTOM}'\nhosted = true\n"
    );
    let lane = format!(
        "[[test_lane]]\nroot = '.'\nall_features = true\njob = 'parallel'\nrunner = '{CUSTOM}'\nhosted = true\n"
    );
    let workflow = DECLARED.replace(
        "runner = \"ubuntu-26.04-scale-set\"\n",
        &format!("runner = \"{CUSTOM}\"\nhosted = true\n"),
    );
    let job = DECLARED.replace(
        "id = \"a\"\n",
        &format!("id = \"a\"\nrunner = \"{CUSTOM}\"\nhosted = true\n"),
    );
    let matrix = format!(
        "id = \"a\"\nrunner = \"${{{{ matrix.runner }}}}\"\nrunner_labels = {{ \"{CUSTOM}\" = true }}\n"
    );
    let leg = format!(
        "{}\n[workflow.job.matrix]\naxes = {{ runner = [\"{CUSTOM}\"] }}\n",
        DECLARED.replace("id = \"a\"\n", &matrix)
    );
    let case = format!(
        "[[workflow]]\nfile = \"declared\"\nname = \"Declared\"\nrunner = \"{RUNNER}\"\nhosted_runner = \"{CUSTOM}\"\nscale_set_runner = \"{RUNNER}\"\n\n[workflow.on.workflow_dispatch]\n\n[[workflow.on.workflow_dispatch.input]]\nname = \"mode\"\ntype = \"choice\"\noptions = [\"case\"]\ndefault = \"case\"\n\n[[workflow.case]]\nid = \"case\"\ntimeout_minutes = 5\n\n[[workflow.case.step]]\nname = \"Step\"\nrun = \"echo ok\"\n"
    );
    let mut accepted = Vec::new();
    for (name, config, workflows) in [
        ("test group", format!("{ONLY}{group}"), DECLARED.to_owned()),
        ("test lane", format!("{ONLY}{lane}"), DECLARED.to_owned()),
        ("workflow", ONLY.to_owned(), workflow),
        ("job", ONLY.to_owned(), job),
        ("matrix leg", ONLY.to_owned(), leg),
        ("case", ONLY.to_owned(), case),
    ] {
        match expected_files(&declared(&config, &workflows)?) {
            Ok(_) => accepted.push(name),
            Err(error) => {
                let error = error.to_string();
                assert!(error.contains("self_hosted_only"), "{name}: {error}");
            }
        }
    }
    assert_eq!(accepted, Vec::<&str>::new());
    Ok(())
}

fn with_credentials(mut view: RepoView) -> Result<RepoView, Box<dyn Error>> {
    edit(
        &mut view,
        &CONFIG_PATH,
        "self_hosted_only = true\n",
        &format!("self_hosted_only = true\ncredential_runner = '{CREDENTIALS}'\n"),
    )?;
    Ok(view)
}

fn runners_of(view: &RepoView, workflow: &str) -> Result<BTreeMap<String, String>, Box<dyn Error>> {
    let prefix = format!(".github/workflows/{workflow} ");
    Ok(jobs(&expected_files(view)?)?
        .into_iter()
        .filter_map(|(id, job)| {
            let id = id.strip_prefix(&prefix)?.to_owned();
            Some((id, job["runs-on"].as_str()?.to_owned()))
        })
        .collect())
}

#[test]
fn credential_runner_takes_only_the_jobs_that_hold_a_credential() -> TestResult {
    let image = runners_of(&with_credentials(self_hosted_image_repo()?)?, "image.yml")?;
    for (job, runner) in [
        ("image-exemptions", CREDENTIALS),
        ("image-cluster-svc-authority", CREDENTIALS),
        ("image-gate", RUNNER),
        ("image-changes", RUNNER),
        ("image-cluster-svc-publish", PUBLISH),
    ] {
        assert_eq!(image.get(job).map(String::as_str), Some(runner), "{job}");
    }
    let released = runners_of(&with_credentials(release("")?)?, "release.yml")?;
    for (job, runner) in [
        ("release-pr", CREDENTIALS),
        ("tag", CREDENTIALS),
        ("publish-app", CREDENTIALS),
        ("gate", RUNNER),
        ("build-app-linux-x64", RUNNER),
        ("sums-app", RUNNER),
    ] {
        assert_eq!(released.get(job).map(String::as_str), Some(runner), "{job}");
    }
    Ok(())
}

#[test]
fn credential_runner_needs_self_hosted_only_and_a_self_hosted_label() -> TestResult {
    for config in [
        format!("runner = '{RUNNER}'\ncredential_runner = '{CREDENTIALS}'\n"),
        format!("{ONLY}credential_runner = 'ubuntu-26.04'\n"),
    ] {
        let error = refused(&private_repo(&["Cargo.toml"], &config, "0.1.129")?)?.to_string();
        assert!(error.contains("`credential_runner`"), "{config}: {error}");
    }
    Ok(())
}
