// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;

use serde_json::Value;
use velnor_gen::{Generated, expected_traced};
use velnor_model::{RepoPath, RepoView};
use velnor_render::PRIVILEGED_SHELL;

use crate::release_token_repo_code::pre_mint_offence;
use crate::release_token_window::window_step_is_exact;
use crate::release_token_excuse::config_of;
use crate::release_expression::{
    expressions, names_key_secret, names_step, names_step_exactly, names_token_output,
    secrets_named,
};
use crate::yaml_tree::document;

pub(crate) const CHECKOUT: &str = "actions/checkout";
pub(crate) const PRODUCER: &str = "private-sources";
const APP_TOKEN: &str = "actions/create-github-app-token";
const HELPER_WORDS: [&str; 2] = ["velnor-ci ", ". \"$VELNOR_EXEC\" "];
const REVOKERS: [&str; 3] = ["fetch ", "fetch-assets ", "revoke-token"];
const FORBIDDEN_ENV: [&str; 3] = ["path", "bash_env", "velnor_exec"];

#[derive(Clone, Default)]
struct Manifest {
    steps: Vec<Value>,
    exceptions: Vec<Value>,
}

#[derive(Clone, Default)]
pub(crate) struct Trusted {
    jobs: BTreeMap<String, Manifest>,
}

#[derive(Clone)]
pub(crate) struct Rendered {
    pub(crate) workflow: Value,
    pub(crate) trusted: Trusted,
}

impl Trusted {
    pub(crate) fn parse(text: &str) -> Result<Self, Box<dyn Error>> {
        let tree = document(text)?;
        let list = |job: &Value, key: &str| job[key].as_array().cloned().unwrap_or_default();
        let jobs = tree["jobs"]
            .as_object()
            .ok_or("no trusted jobs")?
            .iter()
            .map(|(id, job)| {
                let manifest = Manifest {
                    steps: list(job, "steps"),
                    exceptions: list(job, "exceptions"),
                };
                (id.clone(), manifest)
            })
            .collect();
        Ok(Self { jobs })
    }

    pub(crate) fn for_jobs(ids: &[&str], steps: &[Value], exceptions: &[Value]) -> Self {
        let manifest = Manifest {
            steps: steps.to_vec(),
            exceptions: exceptions.to_vec(),
        };
        Self {
            jobs: ids
                .iter()
                .map(|id| ((*id).to_owned(), manifest.clone()))
                .collect(),
        }
    }

    pub(crate) fn generated_steps(&self) -> impl Iterator<Item = (&str, &Value)> {
        self.jobs
            .iter()
            .flat_map(|(id, job)| job.steps.iter().map(move |step| (id.as_str(), step)))
    }

    pub(crate) fn exception_names(&self) -> BTreeSet<(String, String)> {
        self.jobs
            .iter()
            .flat_map(|(id, job)| {
                job.exceptions
                    .iter()
                    .map(move |step| (id.clone(), step["name"].as_str().unwrap_or_default().to_owned()))
            })
            .collect()
    }

    pub(crate) fn map_exceptions(&self, id: &str, change: impl Fn(&mut Value)) -> Self {
        let mut changed = self.clone();
        if let Some(job) = changed.jobs.get_mut(id) {
            job.exceptions.iter_mut().for_each(change);
        }
        changed
    }

    pub(crate) fn replace_step(&self, id: &str, old: &Value, new: &Value) -> Self {
        let mut changed = self.clone();
        if let Some(job) = changed.jobs.get_mut(id) {
            job.steps.iter_mut().filter(|step| *step == old).for_each(|step| *step = new.clone());
        }
        changed
    }

    pub(crate) fn listing(&self, id: &str, from: &str) -> Self {
        let mut changed = self.clone();
        let lent = self.jobs.get(from).map_or_else(Vec::new, |job| job.steps.clone());
        changed.jobs.entry(id.to_owned()).or_default().steps.extend(lent);
        changed
    }

    pub(crate) fn exceptions(&self, id: &str) -> &[Value] {
        self.jobs.get(id).map_or(&[], |job| job.exceptions.as_slice())
    }

    fn trusts(&self, id: &str, step: &Value) -> bool {
        self.jobs.get(id).is_some_and(|job| job.steps.contains(step)) && !runs_commands(step)
    }

    fn excuses(&self, id: &str, step: &Value, before: &[Value]) -> bool {
        config_of(id, step).is_some_and(|config| {
            before.iter().any(|guard| self.trusts(id, guard) && checks_config(guard, step, &config))
        }) && self
            .jobs
            .get(id)
            .is_some_and(|job| job.exceptions.contains(step))
            && !runs_commands(step)
    }
}

pub(crate) fn rendered_of(generated: &Generated, path: &RepoPath) -> Result<Rendered, Box<dyn Error>> {
    let text = generated.files.get(path).ok_or("the workflow was not rendered")?;
    let manifest = generated.trusted.get(path).ok_or("no trusted steps")?;
    Ok(Rendered {
        workflow: document(text)?,
        trusted: Trusted::parse(manifest)?,
    })
}

pub(crate) fn rendered_view(view: &RepoView, path: &RepoPath) -> Result<Rendered, Box<dyn Error>> {
    rendered_of(&expected_traced(view)?, path)
}

pub(crate) fn steps(job: &Value) -> &[Value] {
    job["steps"].as_array().map_or(&[], Vec::as_slice)
}

pub(crate) fn uses(step: &Value, action: &str) -> bool {
    step["uses"]
        .as_str()
        .is_some_and(|used| used.split('@').next() == Some(action))
}

fn helper_subcommand(step: &Value) -> Option<&str> {
    let run = step["run"].as_str()?;
    HELPER_WORDS.iter().find_map(|word| run.strip_prefix(word))
}

fn runs_commands(step: &Value) -> bool {
    helper_subcommand(step).is_some_and(|rest| rest == "run" || rest.starts_with("run "))
}

fn checks_config(guard: &Value, step: &Value, config: &str) -> bool {
    helper_subcommand(guard)
        .and_then(|rest| rest.strip_prefix("release check-config "))
        .is_some_and(|rest| {
            rest.split_whitespace()
                .take_while(|word| !word.starts_with("--"))
                .any(|word| word == config)
        })
        && guard["continue-on-error"] != true
        && (guard.get("if").is_none() || guard["if"] == step["if"])
}

pub(crate) fn mints(step: &Value) -> bool {
    uses(step, APP_TOKEN) || step["run"].as_str().is_some_and(|run| run.contains("app-token"))
}

pub(crate) fn revokes(step: &Value) -> bool {
    helper_subcommand(step).is_some_and(|rest| REVOKERS.iter().any(|word| rest.starts_with(word)))
}

fn consumes(trusted: &Trusted, job: &str, step: &Value, id: &str) -> bool {
    let generated = trusted.trusts(job, step);
    expressions(step).iter().any(|tokens| {
        if generated {
            names_step_exactly(tokens, id)
        } else {
            names_step(tokens, id)
        }
    })
}

fn key_secrets(workflow: &Value) -> Vec<String> {
    workflow["jobs"]
        .as_object()
        .into_iter()
        .flatten()
        .flat_map(|(_, job)| steps(job))
        .filter(|step| mints(step))
        .flat_map(expressions)
        .flat_map(|tokens| secrets_named(&tokens))
        .collect()
}

fn holds_key(value: &Value, keys: &[String]) -> bool {
    expressions(value).iter().any(|tokens| names_key_secret(tokens, keys))
}

fn holds_token(value: &Value) -> bool {
    expressions(value).iter().any(|tokens| names_token_output(tokens))
}

fn without_steps(job: &Value) -> Value {
    let mut scope = job.clone();
    if let Some(map) = scope.as_object_mut() {
        map.remove("steps");
    }
    scope
}

pub(crate) fn mint_ids(steps: &[Value]) -> Vec<String> {
    steps
        .iter()
        .filter(|step| mints(step))
        .filter_map(|step| step["id"].as_str().map(str::to_owned))
        .collect()
}

fn is_token_job(workflow: &Value, job: &Value) -> bool {
    let keys = key_secrets(workflow);
    job["secrets"] == "inherit"
        || steps(job).iter().any(mints)
        || [job, &workflow["env"]]
            .into_iter()
            .any(|scope| holds_key(scope, &keys) || holds_token(scope))
}

fn forbidden_key(key: &str) -> bool {
    let key = key.to_ascii_lowercase();
    FORBIDDEN_ENV.contains(&key.as_str()) || key.starts_with("bash_func_")
}

fn env_is_safe(level: &Value) -> bool {
    level.get("env").is_none_or(|env| {
        env.as_object()
            .is_some_and(|map| !map.keys().any(|key| forbidden_key(key)))
    })
}

fn effective_shell<'a>(workflow: &'a Value, job: &'a Value, step: &'a Value) -> Option<&'a str> {
    [step, &job["defaults"]["run"], &workflow["defaults"]["run"]]
        .into_iter()
        .find_map(|level| level["shell"].as_str())
}

pub(crate) const BEFORE_MINT: &str = "runs before the first mint";
pub(crate) const IN_WINDOW: &str = "runs while a token is alive";
pub(crate) const KEY_WITHOUT_MINT: &str = "holds the App key without minting";
pub(crate) const ENV_REACHES: &str = "an env reaches PATH, BASH_ENV, VELNOR_EXEC or BASH_FUNC_*";
pub(crate) const CONTAINER: &str = "has a container or services";
pub(crate) const SHELL_NOT_PINNED: &str = "is not the pinned shell";
pub(crate) const NAMED_OUTSIDE: &str = "is named outside its steps";
pub(crate) const NOT_DROPPED: &str = "is not dropped last by a generated step";
pub(crate) const NOT_CONSUMED: &str = "nothing consumes the token";
pub(crate) const INHERITS: &str = "inherits every secret, the App key included";
pub(crate) const NOT_A_MINT: &str = "is not a generated mint";

fn name(step: &Value) -> &Value {
    &step["name"]
}

fn scopes_are_clean(workflow: &Value, id: &str, job: &Value) -> Result<(), String> {
    if job.get("container").is_some() || job.get("services").is_some() {
        return Err(format!("{id} {CONTAINER}"));
    }
    if ![workflow, job].into_iter().chain(steps(job)).all(env_is_safe) {
        return Err(format!("{id}: {ENV_REACHES}"));
    }
    if let Some(step) = steps(job).iter().find(|step| {
        step.get("run").is_some() && effective_shell(workflow, job, step) != Some(PRIVILEGED_SHELL)
    }) {
        return Err(format!("{id}: the shell of {} {SHELL_NOT_PINNED} {PRIVILEGED_SHELL}", name(step)));
    }
    if job["secrets"] == "inherit" {
        return Err(format!("{id} {INHERITS}"));
    }
    let scope = without_steps(job);
    let keys = key_secrets(workflow);
    let ids = mint_ids(steps(job));
    if expressions(&scope).iter().any(|tokens| ids.iter().any(|mint| names_step(tokens, mint))) {
        return Err(format!("{id}: a step of the token window {NAMED_OUTSIDE}"));
    }
    if holds_key(&scope, &keys) || holds_token(&scope) || holds_key(&workflow["env"], &keys) {
        return Err(format!("{id}: the key or the token {NAMED_OUTSIDE}"));
    }
    Ok(())
}

pub(crate) fn token_job_is_pinned(
    workflow: &Value,
    trusted: &Trusted,
    id: &str,
    job: &Value,
) -> Result<(), String> {
    scopes_are_clean(workflow, id, job)?;
    let steps = steps(job);
    let keys = key_secrets(workflow);
    if let Some(step) = steps.iter().find(|step| holds_key(step, &keys) && !mints(step)) {
        return Err(format!("{id}: {} {KEY_WITHOUT_MINT}", name(step)));
    }
    let mints: Vec<usize> = (0..steps.len()).filter(|&at| mints(&steps[at])).collect();
    let first = *mints.first().ok_or_else(|| format!("{id}: no step mints a token"))?;
    let mut end = first;
    let mut windows = Vec::new();
    for &mint in &mints {
        if !trusted.trusts(id, &steps[mint]) {
            return Err(format!("{id}: {} {NOT_A_MINT}", name(&steps[mint])));
        }
        let token = steps[mint]["id"]
            .as_str()
            .ok_or_else(|| format!("{id}: a mint step has no id"))?;
        let last = steps
            .iter()
            .rposition(|step| consumes(trusted, id, step, token))
            .filter(|&last| last > mint)
            .ok_or_else(|| format!("{id}: {NOT_CONSUMED} of {token}"))?;
        if !(trusted.trusts(id, &steps[last]) && revokes(&steps[last])) {
            return Err(format!("{id}: the token of {token} {NOT_DROPPED}"));
        }
        windows.push(mint..=last);
        end = end.max(last);
    }
    if let Some(step) = steps[..first]
        .iter()
        .find(|step| !trusted.trusts(id, step) || pre_mint_offence(step).is_some())
    {
        return Err(format!("{id}: {} {BEFORE_MINT}", name(step)));
    }
    let ids = mint_ids(steps);
    let allowed = |at: usize| {
        let step = &steps[at];
        if windows.iter().any(|window| window.contains(&at)) {
            (trusted.trusts(id, step) && window_step_is_exact(step, &ids))
                || trusted.excuses(id, step, &steps[..first])
        } else {
            trusted.trusts(id, step) && pre_mint_offence(step).is_none()
        }
    };
    match (first..=end).find(|&at| !allowed(at)) {
        Some(at) => Err(format!("{id}: {} {IN_WINDOW}", name(&steps[at]))),
        None => Ok(()),
    }
}

pub(crate) fn token_jobs_are_pinned(rendered: &Rendered) -> Result<usize, String> {
    let jobs = rendered.workflow["jobs"].as_object().ok_or("no jobs")?;
    let mut checked = 0;
    for (id, job) in jobs.iter().filter(|(_, job)| is_token_job(&rendered.workflow, job)) {
        token_job_is_pinned(&rendered.workflow, &rendered.trusted, id, job)?;
        checked += 1;
    }
    Ok(checked)
}

pub(crate) fn is_token_job_of(workflow: &Value, id: &str) -> bool {
    workflow["jobs"].get(id).is_some_and(|job| is_token_job(workflow, job))
}
