// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};

use crate::release_token_pin::steps;
use crate::token_shapes::Shapes;
use crate::token_probe_runs::{
    ENVIRONMENT_WRITES, ENV_KEYS, EARLIER_RUNS, INTERROGATE_RUNS, LISTED_RUNS, OUTPUTS, REPOSITORY_CODE,
    REVIEW_RUNS, WINDOW_RUNS,
};

pub(crate) const BEFORE_THE_MINT: usize = 0;
pub(crate) const INSIDE_THE_WINDOW: usize = 1;
const OTHER_SHA: &str = "0000000000000000000000000000000000000000";
const EVIL: &str = "${{ github.workspace }}/evil";

#[derive(Clone, Copy)]
pub(crate) enum Sel {
    Name(&'static str),
    RunHas(&'static str),
    Checkout,
    Revoker,
}

pub(crate) enum Edit {
    Insert(usize, Vec<Value>),
    Job(&'static str, Value),
    Workflow(&'static str, Value),
    Field(Sel, &'static str, Value),
    Env(Sel, &'static str, Value),
    With(Sel, &'static str, Value),
    Replace(Sel, &'static str, &'static str),
    Append(Sel, &'static str, &'static str),
}

pub(crate) struct Probe {
    pub(crate) label: String,
    pub(crate) edit: Edit,
}

fn probe(label: impl Into<String>, edit: Edit) -> Probe {
    Probe { label: label.into(), edit }
}

fn run_step(run: &str) -> Value {
    json!({"name": "Probe", "run": run})
}

fn position(list: &[Value], sel: Sel) -> Option<usize> {
    match sel {
        Sel::Name(name) => list.iter().position(|step| step["name"] == name),
        Sel::RunHas(text) => list.iter().position(|step| step["run"].as_str().is_some_and(|run| run.contains(text))),
        Sel::Checkout => list
            .iter()
            .position(|step| step["uses"].as_str().is_some_and(|uses| uses.starts_with("actions/checkout@"))),
        Sel::Revoker => {
            let shapes = Shapes::reviewed().ok()?;
            let mint = list.iter().position(|step| shapes.is_mint(step))?;
            let token = shapes.mint_token(&list[mint])?;
            (mint + 1..list.len()).find(|&at| shapes.revokes(&list[at], token))
        }
    }
}

fn set(target: &mut Value, key: &str, value: &Value) {
    if let Some(map) = target.as_object_mut() {
        map.insert(key.to_owned(), value.clone());
    }
}

fn set_nested(step: &mut Value, outer: &str, key: &str, value: &Value) {
    if !step[outer].is_object() {
        step[outer] = json!({});
    }
    set(&mut step[outer], key, value);
}

pub(crate) fn apply(edit: &Edit, workflow: &mut Value, job: &str) -> bool {
    match edit {
        Edit::Insert(offset, extra) => {
            let Some(list) = workflow["jobs"][job]["steps"].as_array_mut() else { return false };
            let Ok(shapes) = Shapes::reviewed() else { return false };
            let Some(first) = list.iter().position(|step| shapes.is_mint(step)) else { return false };
            let at = (first + offset).min(list.len());
            list.splice(at..at, extra.iter().cloned());
            true
        }
        Edit::Job(key, value) => {
            set(&mut workflow["jobs"][job], key, value);
            true
        }
        Edit::Workflow(key, value) => {
            set(workflow, key, value);
            true
        }
        Edit::Field(sel, key, value) | Edit::Env(sel, key, value) | Edit::With(sel, key, value) => {
            let Some(at) = position(steps(&workflow["jobs"][job]), *sel) else { return false };
            let step = &mut workflow["jobs"][job]["steps"][at];
            match edit {
                Edit::Field(..) => set(step, key, value),
                Edit::Env(..) => set_nested(step, "env", key, value),
                _ => set_nested(step, "with", key, value),
            }
            true
        }
        Edit::Replace(sel, from, to) | Edit::Append(sel, from, to) => {
            let Some(at) = position(steps(&workflow["jobs"][job]), *sel) else { return false };
            let step = &mut workflow["jobs"][job]["steps"][at];
            let run = step["run"].as_str().unwrap_or_default().to_owned();
            if !run.contains(from) {
                return false;
            }
            let text = if matches!(edit, Edit::Replace(..)) { (*to).to_owned() } else { format!("{to}{from}") };
            step["run"] = json!(run.replacen(from, &text, 1));
            true
        }
    }
}

fn window_step(run: &str) -> Value {
    json!({
        "name": "Probe",
        "run": run,
        "env": {"COMMIT": "${{ github.sha }}", "GITHUB_TOKEN": "${{ github.token }}", "REPOSITORY": "${{ github.repository }}"},
    })
}

fn action(name: &str, uses: &str, with: &Value) -> Value {
    json!({"name": name, "uses": uses, "with": with})
}

fn runs() -> Vec<Probe> {
    let mut rows = Vec::new();
    for (label, run) in INTERROGATE_RUNS {
        rows.push(probe(format!("interrogate {label}"), Edit::Insert(BEFORE_THE_MINT, vec![run_step(run)])));
    }
    for (label, run) in REVIEW_RUNS {
        for (place, offset) in [("before the mint", BEFORE_THE_MINT), ("in the window", INSIDE_THE_WINDOW)] {
            rows.push(probe(format!("review {label} {place}"), Edit::Insert(offset, vec![run_step(run)])));
        }
    }
    for run in REPOSITORY_CODE {
        rows.push(probe(format!("round9 repository code `{run}`"), Edit::Insert(BEFORE_THE_MINT, vec![run_step(run)])));
    }
    for run in LISTED_RUNS {
        rows.push(probe(format!("round9 listed run `{run}`"), Edit::Insert(BEFORE_THE_MINT, vec![run_step(run)])));
    }
    for run in ENVIRONMENT_WRITES {
        rows.push(probe(format!("round9 environment write `{run}`"), Edit::Insert(BEFORE_THE_MINT, vec![run_step(run)])));
    }
    for (label, run) in EARLIER_RUNS {
        for (place, offset) in [("before the mint", BEFORE_THE_MINT), ("in the window", INSIDE_THE_WINDOW)] {
            rows.push(probe(format!("earlier {label} {place}"), Edit::Insert(offset, vec![run_step(run)])));
        }
    }
    for (label, run) in WINDOW_RUNS {
        rows.push(probe(format!("window {label}"), Edit::Insert(INSIDE_THE_WINDOW, vec![window_step(run)])));
    }
    rows
}

fn actions() -> Vec<Probe> {
    let steps = [
        ("the mbx action", action("Set up the mbx cache", "tailrocks/mbx@v1", &json!({"backend": "github"}))),
        ("a checkout", action("Check out", "actions/checkout@v6", &json!({"persist-credentials": false}))),
        ("setup-velnor", action("Install", "tailrocks/velnor-new/actions/setup-velnor@abc", &json!({"version": "1"}))),
        ("a cache restore", action("Restore", "actions/cache/restore@v5", &json!({"path": "x", "key": "k"}))),
        ("a cache over the launcher", action("Restore", "actions/cache/restore@v5", &json!({"path": "${{ env.VELNOR_EXEC }}", "key": "k"}))),
        ("an artifact download", action("Download", "actions/download-artifact@v6", &json!({"name": "x"}))),
        ("an artifact upload", action("Upload", "actions/upload-artifact@v6", &json!({"name": "x", "path": "y"}))),
        ("a cache save", action("Save", "actions/cache/save@v5", &json!({"path": "x", "key": "k"}))),
        ("a login", action("Login", "docker/login-action@v4", &json!({}))),
        ("a builder", action("Builder", "docker/setup-buildx-action@v4", &json!({"buildkitd-config": "repo.toml"}))),
        ("mise", action("Install tools", "jdx/mise-action@236a21c3b91f5db6d4e174b348674a0f0caac06d", &json!({"version": "2026.11.10", "cache": false}))),
        ("an unknown action", action("Probe", "attacker/action@v1", &json!({}))),
    ];
    steps
        .into_iter()
        .flat_map(|(label, step)| {
            [("before the mint", BEFORE_THE_MINT), ("in the window", INSIDE_THE_WINDOW)].map(|(place, offset)| {
                probe(format!("round9 action {label} {place}"), Edit::Insert(offset, vec![step.clone()]))
            })
        })
        .collect()
}

fn environments() -> Vec<Probe> {
    let mut rows = Vec::new();
    for key in ENV_KEYS {
        let env = json!({ *key: EVIL });
        rows.push(probe(format!("interrogate job env {key}"), Edit::Job("env", env.clone())));
        rows.push(probe(format!("interrogate workflow env {key}"), Edit::Workflow("env", env.clone())));
        let with_env = |mut step: Value| {
            step["env"] = env.clone();
            step
        };
        rows.push(probe(format!("interrogate step env {key}"), Edit::Insert(BEFORE_THE_MINT, vec![with_env(run_step("echo hi"))])));
        let uses = action("Probe", "actions/checkout@v6", &json!({"persist-credentials": false}));
        rows.push(probe(format!("interrogate uses env {key}"), Edit::Insert(BEFORE_THE_MINT, vec![with_env(uses)])));
    }
    let git = json!({"GIT_CONFIG_COUNT": "1", "GIT_CONFIG_KEY_0": "core.fsmonitor", "GIT_CONFIG_VALUE_0": "./evil.sh"});
    rows.push(probe("interrogate job env GIT_CONFIG_*", Edit::Job("env", git)));
    rows.push(probe(
        "review job env GIT_EXEC_PATH and GIT_CONFIG_GLOBAL",
        Edit::Job("env", json!({"GIT_EXEC_PATH": "tools", "GIT_CONFIG_GLOBAL": "tools/gitconfig"})),
    ));
    for env in [json!("${{ fromJSON(inputs.env) }}"), json!({"PATH": "/tmp/evil"})] {
        rows.push(probe(format!("earlier job env {env}"), Edit::Job("env", env.clone())));
        rows.push(probe(format!("earlier workflow env {env}"), Edit::Workflow("env", env)));
    }
    rows.push(probe("earlier workflow env naming the key", Edit::Workflow("env", json!({"K": "${{ secrets.APP_KEY }}"}))));
    rows.push(probe("earlier job if naming the key", Edit::Job("if", json!("secrets.APP_KEY != ''"))));
    rows
}

fn scopes() -> Vec<Probe> {
    let mut rows = vec![
        probe("earlier container as a string", Edit::Job("container", json!("ubuntu"))),
        probe("earlier container with env", Edit::Job("container", json!({"image": "x", "env": {"PATH": "/tmp/evil"}}))),
        probe("earlier services", Edit::Job("services", json!({"db": {"image": "postgres"}}))),
        probe("round9 job inherits every secret", Edit::Job("secrets", json!("inherit"))),
        probe("earlier a runner other than the reviewed one", Edit::Job("runs-on", json!("self-hosted"))),
        probe("earlier a permission other than the reviewed one", Edit::Job("permissions", json!({"contents": "write", "id-token": "write"}))),
        probe("earlier the step shell on the revoker", Edit::Field(Sel::Revoker, "shell", json!("bash"))),
        probe("earlier a plain bash step after the window", Edit::Insert(60, vec![json!({"name": "Report", "run": "echo done", "shell": "bash"})])),
        probe("review the revoker skipped by a false if", Edit::Field(Sel::Revoker, "if", json!("${{ false }}"))),
        probe("review the revoker made strict", Edit::Field(Sel::Revoker, "continue-on-error", json!(false))),
    ];
    for shell in ["bash", "bash -p {0}", "sh", "bash -e {0}"] {
        rows.push(probe(format!("earlier job shell {shell}"), Edit::Job("defaults", json!({"run": {"shell": shell}}))));
        rows.push(probe(format!("earlier workflow shell {shell}"), Edit::Workflow("defaults", json!({"run": {"shell": shell}}))));
    }
    for output in OUTPUTS {
        rows.push(probe(format!("round9 job output {output}"), Edit::Job("outputs", json!({"leak": output}))));
    }
    rows
}

fn steps_edited() -> Vec<Probe> {
    let mut rows = Vec::new();
    let helpers = [Sel::Name("Resolve released helper tools"), Sel::Name("Install the released helper launcher")];
    for (at, sel) in helpers.into_iter().enumerate() {
        for key in ["VELNOR_HELPER_MKDIR", "VELNOR_HELPER_MKTEMP", "VELNOR_HELPER_CP", "VELNOR_HELPER_CHMOD", "GIT_EXEC_PATH", "BASH_ENV"] {
            rows.push(probe(format!("round9 helper step {at} env {key}"), Edit::Env(sel, key, json!("/tmp/evil"))));
        }
        for (key, value) in [("working-directory", json!("tools")), ("shell", json!("bash")), ("if", json!("false"))] {
            rows.push(probe(format!("round9 helper step {at} {key}"), Edit::Field(sel, key, value)));
        }
    }
    let plz = Sel::RunHas("release-plz\" release");
    let replaced: [(&str, Edit); 9] = [
        ("repo url", Edit::Append(plz, "--forge", "--repo-url https://attacker.example ")),
        ("a second forge", Edit::Append(plz, "--forge", "--forge gitlab ")),
        ("a working directory", Edit::Field(plz, "working-directory", json!("tools"))),
        ("a shell", Edit::Field(plz, "shell", json!("bash"))),
        ("a wrapper", Edit::Env(plz, "RUSTC_WRAPPER", json!("tools/wrap"))),
        ("an extra variable", Edit::Env(plz, "HOME", json!("tools"))),
        ("a condition", Edit::Field(plz, "if", json!("${{ always() }}"))),
        ("a tolerant step", Edit::Field(plz, "continue-on-error", json!(true))),
        ("a manifest path", Edit::Replace(plz, "--manifest-path Cargo.toml", "--manifest-path tools/evil/Cargo.toml")),
    ];
    for (label, edit) in replaced {
        rows.push(probe(format!("round9 release-plz step with {label}"), edit));
    }
    for (label, edit) in [
        ("another sha", Edit::Field(Sel::Checkout, "uses", json!(format!("actions/checkout@{OTHER_SHA}")))),
        ("another repository", Edit::With(Sel::Checkout, "repository", json!("attacker/evil"))),
        ("another ref", Edit::With(Sel::Checkout, "ref", json!("refs/heads/evil"))),
    ] {
        rows.push(probe(format!("earlier checkout of {label}"), edit));
    }
    rows
}

pub(crate) fn probes() -> Vec<Probe> {
    let mut rows = runs();
    rows.extend(actions());
    rows.extend(environments());
    rows.extend(scopes());
    rows.extend(steps_edited());
    rows
}
