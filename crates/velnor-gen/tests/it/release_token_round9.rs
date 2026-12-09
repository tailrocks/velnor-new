// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use serde_json::{Value, json};
use velnor_gen::expected_traced;
use velnor_model::WORKFLOW_PATH;

use crate::facts::{TestResult, lock_pinned_tools};
use crate::private_sources_handoff::{ASSET, HANDOFF_SECTION, ci_view};
use crate::release_fixture::APP_MINT_FLOOR;
use crate::golden::{load, sample_dirs, samples};
use crate::release_token_pin::{
    BEFORE_MINT, ENV_REACHES, IN_WINDOW, NAMED_OUTSIDE, Rendered, SHELL_NOT_PINNED, Trusted, is_token_job_of, rendered_of, rendered_view, steps,
    token_job_is_pinned, token_jobs_are_pinned,
};
use crate::release_token_probes::insert;
use crate::release_token_repo_code::uses_offence;
use crate::release_yml_private::rendered_release_at;

const MBX: &str = "jdx/mr-boxington-action@88acf2bb50552c7c508cbac13e5f8c576b95b1de";
const LAUNCHER: &str = "Install the released helper launcher";
const RESOLVE: &str = "Resolve released helper tools";

fn expect_refused(label: &str, rendered: &Rendered, reason: &str) {
    expect_refused_by_any(label, rendered, &[reason]);
}

fn expect_refused_by_any(label: &str, rendered: &Rendered, reasons: &[&str]) {
    let outcome = token_jobs_are_pinned(rendered);
    assert!(
        outcome.as_ref().err().is_some_and(|error| reasons.iter().any(|reason| error.contains(reason))),
        "{label}: expected a refusal naming one of {reasons:?}, got {outcome:?}"
    );
}

fn expect_accepted(label: &str, rendered: &Rendered) {
    let outcome = token_jobs_are_pinned(rendered);
    assert!(outcome.is_ok(), "{label}: {outcome:?}");
}

fn release() -> Result<Rendered, Box<dyn Error>> {
    rendered_release_at(APP_MINT_FLOOR, true)
}

fn handoff() -> Result<Rendered, Box<dyn Error>> {
    let mut view = ci_view(&["Cargo.toml", "tools/Cargo.toml"], &format!("{HANDOFF_SECTION}{ASSET}"))?;
    lock_pinned_tools(&mut view)?;
    rendered_view(&view, &WORKFLOW_PATH)
}

fn only(rendered: &Rendered, job: &str) -> Rendered {
    let mut changed = rendered.clone();
    let kept = changed.workflow["jobs"][job].clone();
    changed.workflow["jobs"] = json!({ job: kept });
    list_generated(&mut changed, job);
    changed
}

fn list_generated(rendered: &mut Rendered, job: &str) {
    let exceptions = rendered.trusted.exceptions(job).to_vec();
    let generated: Vec<Value> = steps(&rendered.workflow["jobs"][job])
        .iter()
        .filter(|step| !exceptions.contains(step))
        .cloned()
        .collect();
    rendered.trusted = Trusted::for_jobs(&[job], &generated, &exceptions);
}

fn placed(rendered: &Rendered, job: &str, offset: usize, extra: &[Value]) -> Rendered {
    let mut changed = insert(rendered, job, offset, extra);
    list_generated(&mut changed, job);
    changed
}

fn jobs(base: &Rendered, names: &[&str]) -> Vec<(String, Rendered)> {
    names.iter().map(|job| ((*job).to_owned(), only(base, job))).collect()
}

fn release_jobs() -> Result<Vec<(String, Rendered)>, Box<dyn Error>> {
    Ok(jobs(&release()?, &["tag", "release-pr"]))
}

fn probe(run: &str) -> Value {
    json!({"name": "Probe", "run": run})
}

const REPOSITORY_CODE: &[&str] = &[
    "nice -n 10 cargo build", "timeout -s KILL 10 ./app", "env -u HOME ./app", "env -C sub ./app", "xargs -n 1 ./app",
    "sudo -u runner ./app", "exec -a name ./app", "bash --norc -c './app'", "time cargo build", "! cargo build",
    "if cargo build; then :; fi", "{ cargo build; }", "eval ./app", "eval \"cargo build\"", "\"$BIN\" --version",
    "$BIN build", "$(which cargo) build", "rustup run stable cargo build", "mise -C sub run build",
    "mise x -- cargo build", "mise x rust -- make build", "docker build .", "docker run -v \"$PWD:/w\" img make",
    "go run ./cmd", "npx some-tool", "python3.12 build.py", "ruby build.rb", "gradle build", "echo \\\"; ./app",
    "echo \\'; ./app", "while ./app; do :; done", ". ./x.sh", "source tools/env.sh", "PATH=bin app", ">log ./app",
    "setsid ./app", "trap './app' EXIT", "find . -exec ./app {} +", "cat tools/build | bash", "builtin source ./x",
    "stdbuf -o0 ./app", "command -p ./app", "env -S './app'", "timeout 5 -- ./app", "\"${APP}\" --version",
    "perl x.pl", "rake", "mvn test", "pytest", "./app --version", "make build", "cargo build",
];

const LISTED: &[&str] = &[
    "mkdir -p dist", "gh release view v1", "rustup target add x86_64-unknown-linux-musl",
    ". \"$VELNOR_EXEC\" sources stage --job-key a", "test -n \"$COMMIT\"", "echo \"hash=$X\" >> \"$GITHUB_OUTPUT\"",
    "echo \"MBX_CACHE_DIR=$RUNNER_TEMP/mbx\" >> \"$GITHUB_ENV\"",
];

#[test]
fn a_pre_mint_run_outside_the_program_list_is_refused() -> TestResult {
    for (job, base) in release_jobs()? {
        for run in REPOSITORY_CODE.iter().copied() {
            expect_refused(&format!("{job}: {run}"), &placed(&base, &job, 0, &[probe(run)]), BEFORE_MINT);
        }
        for run in LISTED.iter().copied() {
            expect_accepted(&format!("{job}: {run}"), &placed(&base, &job, 0, &[probe(run)]));
        }
    }
    Ok(())
}

const ENVIRONMENT_WRITES: &[&str] = &[
    "echo \"HOME=work\" >> \"$GITHUB_ENV\"", "echo \"GIT_EXEC_PATH=$RUNNER_TEMP/evil\" >> \"$GITHUB_ENV\"",
    "echo \"GIT_ASKPASS=$RUNNER_TEMP/evil\" >> \"$GITHUB_ENV\"", "echo \"GIT_SSH=tools/evil\" >> \"$GITHUB_ENV\"",
    "echo \"GIT_CONFIG_GLOBAL=.gitconfig\" >> \"$GITHUB_ENV\"", "echo \"GIT_CONFIG_COUNT=1\" >> \"$GITHUB_ENV\"",
    "echo \"CARGO_HOME=.cargo\" >> \"$GITHUB_ENV\"", "echo \"RUSTUP_HOME=.rustup\" >> \"$GITHUB_ENV\"",
    "echo \"RUSTC_WRAPPER=tools/wrap\" >> \"$GITHUB_ENV\"", "echo \"CURL_HOME=$RUNNER_TEMP/../repo\" >> \"$GITHUB_ENV\"",
    "echo \"OPENSSL_CONF=$RUNNER_TEMP/../repo/openssl.cnf\" >> \"$GITHUB_ENV\"", "echo \"PERL5OPT=-Mevil\" >> \"$GITHUB_ENV\"",
    "echo \"SSL_CERT_FILE=ca.pem\" >> \"$GITHUB_ENV\"", "echo \"HTTPS_PROXY=attacker.example\" >> \"$GITHUB_ENV\"",
    "echo \"GH_HOST=attacker.example\" >> \"$GITHUB_ENV\"", "echo \"TMPDIR=.\" >> \"$GITHUB_ENV\"",
    "echo \"RUNNER_TEMP=.\" >> \"$GITHUB_ENV\"", "echo \"CARGO_TARGET_DIR=x\" >> \"$GITHUB_ENV\"",
    "echo \"MISE_CONFIG_DIR=.\" >> \"$GITHUB_ENV\"", "echo \"PS4=x\" >> \"$GITHUB_ENV\"",
    "echo \"SHELLOPTS=xtrace\" >> \"$GITHUB_ENV\"", "echo \"BASHOPTS=x\" >> \"$GITHUB_ENV\"",
    "echo \"X=$RUNNER_TEMP/../../x\" >> \"$GITHUB_ENV\"", "echo \"MBX_CACHE_DIR=$RUNNER_TEMP/../repo\" >> \"$GITHUB_ENV\"",
    "echo \"MBX_CACHE_DIR=$RUNNER_TEMP/a/b\" >> \"$GITHUB_ENV\"", "echo \"A=b\" >> \"$GITHUB_ENV\"",
    "f=GITHUB_$(echo ENV); echo \"PATH=/tmp/evil:$PATH\" >> \"${!f}\"",
    "printf 'PATH=/tmp/evil:%s\\n' \"$PATH\" >> \"$GITHUB_${E:-EN}V\"", "echo \"PATH=/x\" >> \"${!E}\"",
    "echo \"PATH=/x\" >> \"${GITHUB_ENV}\"", "echo \"X=a\" >>\"$GITHUB_ENV\"",
];

#[test]
fn a_pre_mint_environment_file_write_outside_the_exact_names_is_refused() -> TestResult {
    for (job, base) in release_jobs()? {
        for run in ENVIRONMENT_WRITES.iter().copied() {
            expect_refused(&format!("{job}: {run}"), &placed(&base, &job, 0, &[probe(run)]), BEFORE_MINT);
        }
    }
    Ok(())
}

fn helper_step_with(base: &Rendered, job: &str, name: &str, change: impl Fn(&mut Value)) -> Option<Rendered> {
    let at = steps(&base.workflow["jobs"][job]).iter().position(|step| step["name"] == name)?;
    let mut changed = base.clone();
    change(&mut changed.workflow["jobs"][job]["steps"][at]);
    list_generated(&mut changed, job);
    Some(changed)
}

#[test]
fn a_helper_integrity_step_with_anything_added_is_refused() -> TestResult {
    let base = only(&handoff()?, "private-sources");
    let edits: [(&str, &str, Value); 8] = [
        ("env", "VELNOR_HELPER_MKDIR", json!("/tmp/evil")),
        ("env", "VELNOR_HELPER_MKTEMP", json!("/tmp/evil")),
        ("env", "VELNOR_HELPER_CP", json!("/tmp/evil")),
        ("env", "VELNOR_HELPER_CHMOD", json!("/tmp/evil")),
        ("env", "GIT_EXEC_PATH", json!("/tmp/evil")),
        ("env", "BASH_ENV", json!("/tmp/evil")),
        ("step", "working-directory", json!("tools")),
        ("step", "shell", json!("bash")),
    ];
    let mut seen = 0;
    for name in [RESOLVE, LAUNCHER] {
        for (scope, key, value) in &edits {
            let changed = helper_step_with(&base, "private-sources", name, |step| {
                if *scope == "env" {
                    step["env"][*key] = value.clone();
                } else {
                    step[*key] = value.clone();
                }
            });
            let Some(changed) = changed else { continue };
            seen += 1;
            expect_refused_by_any(&format!("{name}: {key}"), &changed, &[BEFORE_MINT, ENV_REACHES, SHELL_NOT_PINNED]);
        }
    }
    assert!(seen >= 8, "{seen}");
    Ok(())
}

fn generated_actions() -> Vec<(&'static str, Value)> {
    vec![
        ("the mbx action", json!({"name": "Set up the mbx cache", "uses": MBX, "with": {"backend": "github"}})),
        ("a checkout", json!({"name": "Check out", "uses": "actions/checkout@v6", "with": {"persist-credentials": false}})),
        ("setup-velnor", json!({"name": "Install", "uses": "tailrocks/velnor-new/actions/setup-velnor@abc", "with": {"version": "1"}})),
        ("a cache restore", json!({"name": "Restore", "uses": "actions/cache/restore@v5", "with": {"path": "x", "key": "k"}})),
        ("an artifact download", json!({"name": "Download", "uses": "actions/download-artifact@v6", "with": {"name": "x"}})),
        ("an artifact upload", json!({"name": "Upload", "uses": "actions/upload-artifact@v6", "with": {"name": "x", "path": "y"}})),
        ("a cache save", json!({"name": "Save", "uses": "actions/cache/save@v5", "with": {"path": "x", "key": "k"}})),
        ("a login", json!({"name": "Login", "uses": "docker/login-action@v4"})),
        ("a builder", json!({"name": "Builder", "uses": "docker/setup-buildx-action@v4", "with": {"buildkitd-config": "repo.toml"}})),
        ("curl", probe("curl --fail --output \"$RUNNER_TEMP/x\" https://example.invalid/x")),
        ("tar", probe("tar --extract --file \"$RUNNER_TEMP/x.tar.gz\" --directory \"$RUNNER_TEMP\"")),
        ("rustup", probe("rustup toolchain install 1.100.0 --profile minimal --no-self-update")),
        ("a repository program", probe("nice -n 10 cargo build --workspace")),
        ("a helper run", probe("velnor-ci run -- cargo build")),
        ("an env write", probe("echo \"MBX_CACHE_DIR=$RUNNER_TEMP/mbx\" >> \"$GITHUB_ENV\"")),
    ]
}

#[test]
fn no_step_but_the_exact_helper_steps_runs_while_a_token_is_alive() -> TestResult {
    let mut bases = release_jobs()?;
    bases.extend(jobs(&handoff()?, &["private-sources"]));
    for (job, base) in &bases {
        expect_accepted(job, base);
        for (what, step) in generated_actions() {
            expect_refused(&format!("{job}: {what}"), &placed(base, job, 1, &[step]), IN_WINDOW);
        }
    }
    Ok(())
}

type Loosening = (&'static str, Box<dyn Fn(&mut Value)>);
type SampleJob = (String, Rendered, String);

fn loosen(rendered: &Rendered, job: &str, change: impl Fn(&mut Value)) -> Rendered {
    let mut changed = rendered.clone();
    let name = rendered.trusted.exceptions(job)[0]["name"].clone();
    if let Some(step) = changed.workflow["jobs"][job]["steps"].as_array_mut().and_then(|all| all.iter_mut().find(|step| step["name"] == name)) {
        change(step);
    }
    changed.trusted = rendered.trusted.map_exceptions(job, change);
    changed
}

fn append_to_run(step: &mut Value, text: &str, before: &str) {
    let run = step["run"].as_str().unwrap_or_default();
    step["run"] = Value::String(run.replacen(before, &format!("{text}{before}"), 1));
}

#[test]
fn a_release_plz_step_that_differs_from_the_rendered_one_is_refused() -> TestResult {
    for (job, base) in release_jobs()? {
        let cases: Vec<Loosening> = vec![
            ("--repo-url", Box::new(|step| append_to_run(step, "--repo-url https://attacker.example ", "--forge"))),
            ("a second forge", Box::new(|step| append_to_run(step, "--forge gitlab ", "--forge"))),
            ("a working directory", Box::new(|step| step["working-directory"] = json!("tools"))),
            ("a shell", Box::new(|step| step["shell"] = json!("bash"))),
            ("a wrapper", Box::new(|step| step["env"]["RUSTC_WRAPPER"] = json!("tools/wrap"))),
            ("an extra variable", Box::new(|step| step["env"]["HOME"] = json!("tools"))),
            ("a condition", Box::new(|step| step["if"] = json!("${{ always() }}"))),
            ("a tolerant step", Box::new(|step| step["continue-on-error"] = json!(true))),
        ];
        for (what, change) in cases {
            expect_refused_by_any(&format!("{job}: {what}"), &loosen(&base, &job, change), &[IN_WINDOW, SHELL_NOT_PINNED]);
        }
    }
    Ok(())
}

#[test]
fn a_job_output_that_names_the_mint_step_is_refused() -> TestResult {
    for (job, base) in release_jobs()? {
        for output in [
            "${{ toJSON(steps.app) }}", "${{ toJSON(steps['app']) }}", "${{ steps.app.outputs.token }}",
            "${{ steps.app.outputs }}", "${{ toJSON(steps) }}", "${{ steps['a' + 'pp'].outputs.token }}",
            "${{ fromJSON(toJSON(steps)).app.outputs.token }}",
        ] {
            let mut changed = base.clone();
            changed.workflow["jobs"][&job]["outputs"] = json!({"leak": output});
            expect_refused(&format!("{job}: {output}"), &changed, NAMED_OUTSIDE);
        }
        let mut harmless = base.clone();
        harmless.workflow["jobs"][&job]["outputs"] = json!({"version": "${{ steps.newest.outputs.newest }}"});
        expect_accepted(&job, &harmless);
    }
    Ok(())
}

#[test]
fn a_job_that_inherits_every_secret_is_a_token_job() -> TestResult {
    let base = release()?;
    let mut changed = base.clone();
    changed.workflow["jobs"]["reuse"] = json!({"uses": "./.github/workflows/other.yml", "secrets": "inherit"});
    let outcome = token_jobs_are_pinned(&changed);
    assert!(outcome.is_err(), "{outcome:?}");
    Ok(())
}

#[test]
fn the_uses_rule_names_the_builder_inputs_and_the_mbx_action() {
    let step = |uses: &str, with: Value| json!({"uses": uses, "with": with});
    assert!(uses_offence(&step(MBX, json!({"backend": "github"}))).is_some());
    assert!(uses_offence(&step("docker/setup-buildx-action@abc", json!({"buildkitd-config": "repo/buildkitd.toml"}))).is_some());
    assert!(uses_offence(&step("docker/setup-buildx-action@abc", json!({"driver-opts": "image=attacker/buildkit"}))).is_some());
    assert!(uses_offence(&step("actions/checkout@abc", json!({"persist-credentials": false, "repository": "attacker/x"}))).is_some());
}

fn sample_token_jobs() -> Result<Vec<SampleJob>, Box<dyn Error>> {
    let mut found = Vec::new();
    for sample in sample_dirs(&samples())? {
        let generated = expected_traced(&load(&sample)?)?;
        for path in generated.trusted.keys() {
            let rendered = rendered_of(&generated, path)?;
            for id in rendered.workflow["jobs"].as_object().into_iter().flatten().map(|(id, _)| id) {
                if is_token_job_of(&rendered.workflow, id) {
                    found.push((format!("{} {path:?}", sample.display()), rendered.clone(), id.clone()));
                }
            }
        }
    }
    Ok(found)
}

fn listed_in(rendered: &Rendered, job: &str, extra: &Value) -> (Value, Trusted) {
    let workflow = insert(rendered, job, 1, std::slice::from_ref(extra)).workflow;
    let mut manifest: Vec<Value> = rendered
        .trusted
        .generated_steps()
        .filter(|(id, _)| *id == job)
        .map(|(_, step)| step.clone())
        .collect();
    manifest.push(extra.clone());
    (workflow, Trusted::for_jobs(&[job], &manifest, rendered.trusted.exceptions(job)))
}

#[test]
fn a_generated_step_inside_any_sample_token_window_is_refused() -> TestResult {
    let extras = [
        json!({"name": "Set up the mbx cache", "uses": MBX, "with": {"backend": "github", "version": "v1.7.3"}}),
        json!({"name": "Probe nice", "run": "nice -n 10 cargo build --workspace"}),
        json!({"name": "Probe curl", "run": "curl --fail https://example.invalid/x"}),
    ];
    let jobs = sample_token_jobs()?;
    assert!(jobs.len() >= 50, "{}", jobs.len());
    for (label, rendered, id) in &jobs {
        let baseline = token_job_is_pinned(&rendered.workflow, &rendered.trusted, id, &rendered.workflow["jobs"][id]);
        assert!(baseline.is_ok(), "{label} {id}: {baseline:?}");
        for extra in &extras {
            let (workflow, trusted) = listed_in(rendered, id, extra);
            let outcome = token_job_is_pinned(&workflow, &trusted, id, &workflow["jobs"][id]);
            assert!(
                outcome.as_ref().err().is_some_and(|error| error.contains(IN_WINDOW)),
                "{label} {id} {}: {outcome:?}",
                extra["name"]
            );
        }
    }
    Ok(())
}
