// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::secrets::secret_job_violations;
use super::uniqueness::{duplicate_artifact_names, duplicate_job_ids, shared_job_names};
use super::{
    ALLOWED_ACTIONS, APP_TOKEN_ACTION, FORBIDDEN_SYMBOLS, FORBIDDEN_WORDS, MAX_ENV_CHARACTERS,
    MAX_EXPRESSION_CHARACTERS, MAX_RUN_CHARACTERS, MISE_ACTION, RenderedJob, RenderedStep,
    RenderedWorkflow, Rule, RuleViolation, Value,
};
use crate::key_length::longest_cache_key;
use crate::pinned_actions::{credential_rules, pin_rules};
use velnor_model::CACHE_KEY_MAX_UNITS;

pub fn check_rules(workflow: &RenderedWorkflow) -> Result<(), Vec<RuleViolation>> {
    let violations: Vec<RuleViolation> = private_sources_cycle(workflow)
        .into_iter()
        .chain(shared_job_names(workflow))
        .chain(duplicate_job_ids(workflow))
        .chain(duplicate_artifact_names(workflow))
        .chain(workflow.jobs.iter().flat_map(|job| {
            let holds_token = holds_app_token(job);
            let last = job.steps.len().saturating_sub(1);
            let step_violations = job.steps.iter().enumerate().flat_map(move |(index, step)| {
                let mut rules = step_rules(step);
                if crate::combined_cache::before_last(step, index, last) {
                    rules.push(Rule::CombinedCacheNotLastStep);
                }
                if holds_token {
                    token_step_rules(job, step, &mut rules);
                }
                rules.into_iter().map(move |rule| RuleViolation {
                    job: job.id.clone(),
                    step: index,
                    rule,
                })
            });
            step_violations
                .chain(secret_job_violations(job, holds_token))
                .chain(shared_names(job))
                .chain(unparsable_twins(job))
                .chain(soundness_violations(job))
        }))
        .collect();
    if violations.is_empty() {
        Ok(())
    } else {
        Err(violations)
    }
}

fn private_sources_cycle(workflow: &RenderedWorkflow) -> Option<RuleViolation> {
    let producer_job = velnor_model::PRIVATE_SOURCES_JOB;
    let producer_id = producer_job.as_str();
    let producer = workflow.jobs.iter().find(|job| job.id == producer_id)?;
    let recipients: Vec<_> = workflow
        .jobs
        .iter()
        .filter(|job| {
            job.steps
                .iter()
                .any(|step| step.id.as_deref() == Some(crate::private_handoff::KEY_STEP))
        })
        .collect();
    let recipient_ids: Vec<_> = recipients.iter().map(|job| job.id.as_str()).collect();
    let mut stack: Vec<(String, Vec<String>)> = producer
        .needs
        .iter()
        .map(|need| (need.clone(), vec![producer_id.to_owned(), need.clone()]))
        .collect();
    while let Some((id, path)) = stack.pop() {
        if recipient_ids.contains(&id.as_str()) {
            return Some(RuleViolation {
                job: producer_id.to_owned(),
                step: 0,
                rule: Rule::PrivateSourcesCycle(path),
            });
        }
        if let Some(job) = workflow.jobs.iter().find(|job| job.id == id) {
            for need in &job.needs {
                if !path.contains(need) {
                    let mut next = path.clone();
                    next.push(need.clone());
                    stack.push((need.clone(), next));
                }
            }
        }
    }
    None
}

fn shared_names(job: &RenderedJob) -> impl Iterator<Item = RuleViolation> + '_ {
    job.steps
        .iter()
        .enumerate()
        .filter_map(move |(index, step)| {
            let reusable = step.reuse.is_some();
            let shared = job
                .steps
                .iter()
                .filter(|other| other.name == step.name)
                .count()
                > 1;
            (reusable && shared).then(|| RuleViolation {
                job: job.id.clone(),
                step: index,
                rule: Rule::ReusableStepNameShared(step.name.clone()),
            })
        })
}

fn unparsable_twins(job: &RenderedJob) -> impl Iterator<Item = RuleViolation> + '_ {
    job.steps
        .iter()
        .enumerate()
        .filter_map(move |(index, step)| {
            let twin = step.reuse.as_ref().is_some_and(|reuse| reuse.build_only);
            (twin && step.run.is_none()).then(|| RuleViolation {
                job: job.id.clone(),
                step: index,
                rule: Rule::BuildOnlyTwinUnparsable(step.name.clone()),
            })
        })
}

pub(crate) fn holds_app_token(job: &RenderedJob) -> bool {
    job.steps.iter().any(|step| {
        ![
            crate::private_steps::TOKEN_STEP,
            crate::private_steps::release_asset_steps::TOKEN_STEP,
        ]
        .contains(&step.id.as_deref().unwrap_or_default())
            && (step
                .uses
                .as_deref()
                .is_some_and(|uses| uses.split('@').next() == Some(APP_TOKEN_ACTION))
                || step.run.as_deref().is_some_and(|run| {
                    ["velnor-ci ", crate::helper_integrity::INVOCATION_PREFIX]
                        .iter()
                        .any(|prefix| {
                            run.strip_prefix(prefix)
                                .is_some_and(|command| command.starts_with("app-token "))
                        })
                }))
    })
}

fn token_step_rules(job: &RenderedJob, step: &RenderedStep, rules: &mut Vec<Rule>) {
    if step
        .uses
        .as_deref()
        .is_some_and(|uses| uses.split('@').next() == Some(MISE_ACTION))
        && !(crate::release_isolation::isolated_action(step)
            && crate::release_isolation::sets_isolation(job)
            && !crate::release_isolation::overrides_isolation(step))
    {
        rules.push(Rule::MiseActionInTokenJob);
    }
    if let Some(run) = step.run.as_deref() {
        rules.extend(crate::token_commands::rules(run));
    }
}

fn step_rules(step: &RenderedStep) -> Vec<Rule> {
    let mut rules = Vec::new();
    if let Some(run) = step.run.as_deref() {
        run_rules(run, &mut rules);
    }
    if step.run.is_some() == step.uses.is_some() {
        rules.push(Rule::NotExactlyOneOfRunAndUses);
    }
    if step.shell.is_some() {
        rules.push(Rule::ShellKey);
    }
    if let Some(uses) = &step.uses {
        action_rules(uses, &mut rules);
    }
    credential_rules(step, &mut rules);
    if let Some(length) = longest_cache_key(step)
        && length > CACHE_KEY_MAX_UNITS
    {
        rules.push(Rule::CacheKeyTooLong(length));
    }
    if let Some(length) = longest_env(step)
        && length > MAX_ENV_CHARACTERS
    {
        rules.push(Rule::EnvTooLong(length));
    }
    if let Some(length) = longest_expression(step)
        && length > MAX_EXPRESSION_CHARACTERS
    {
        rules.push(Rule::ExpressionTooLong(length));
    }
    if let Some(length) = step.condition.as_deref().map(condition_length)
        && length > MAX_EXPRESSION_CHARACTERS
    {
        rules.push(Rule::ConditionTooLong(length));
    }
    rules
}

fn condition_length(condition: &str) -> usize {
    let text = condition.trim();
    text.strip_prefix("${{")
        .and_then(|inner| inner.strip_suffix("}}"))
        .map_or(text, str::trim)
        .encode_utf16()
        .count()
}

fn longest_expression(step: &RenderedStep) -> Option<usize> {
    step.env
        .iter()
        .filter_map(|(_, value)| match value {
            Value::Expr(text) | Value::BoundedExpr { text, .. } => {
                Some(crate::expression_length::joined_length(text))
            }
            _ => None,
        })
        .max()
}

fn longest_env(step: &RenderedStep) -> Option<usize> {
    step.env
        .iter()
        .filter_map(|(_, value)| match value {
            Value::Text(text) => Some(text.len()),
            Value::BoundedExpr { max_bytes, .. } => Some(*max_bytes),
            _ => None,
        })
        .max()
}

fn run_rules(run: &str, rules: &mut Vec<Rule>) {
    if run.contains(['\n', '\r', '\u{85}', '\u{2028}', '\u{2029}']) {
        rules.push(Rule::MultiLineRun);
    }
    let command = run
        .strip_prefix(crate::helper_integrity::INVOCATION_PREFIX)
        .unwrap_or(run);
    for word in FORBIDDEN_WORDS {
        if has_word(run, word) {
            rules.push(Rule::ForbiddenSyntax(word));
        }
    }
    for symbol in FORBIDDEN_SYMBOLS {
        if command.contains(symbol) {
            rules.push(Rule::ForbiddenSyntax(symbol));
        }
    }
    if run.chars().count() > MAX_RUN_CHARACTERS {
        rules.push(Rule::RunTooLong);
    }
    if run.contains("${{") {
        rules.push(Rule::ExpressionInRun);
    }
}

fn has_word(run: &str, word: &str) -> bool {
    run.match_indices(word).any(|(start, _)| {
        let before = run[..start].chars().next_back();
        let after = run[start + word.len()..].chars().next();
        before.is_none_or(char::is_whitespace) && after.is_some_and(char::is_whitespace)
    })
}

fn action_rules(uses: &str, rules: &mut Vec<Rule>) {
    if uses.starts_with("./") {
        if velnor_workflows::LocalAction::parse(uses).is_none() {
            rules.push(Rule::ActionNotAllowed(uses.to_owned()));
        }
        return;
    }
    let (action, reference) = uses.split_once('@').unwrap_or((uses, ""));
    if !ALLOWED_ACTIONS.contains(&action) {
        rules.push(Rule::ActionNotAllowed(action.to_owned()));
    }
    let pinned = reference.len() == 40
        && reference
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
    if pinned {
        pin_rules(action, reference, rules);
    } else {
        rules.push(Rule::ActionNotPinned(uses.to_owned()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn workflow(relay_needs_recipient: bool) -> RenderedWorkflow {
        let recipient = |id: &str| RenderedJob {
            id: id.to_owned(),
            timeout_minutes: 30,
            steps: vec![RenderedStep {
                id: Some(crate::private_handoff::KEY_STEP.to_owned()),
                ..RenderedStep::generated()
            }],
            ..RenderedJob::default()
        };
        let relay = RenderedJob {
            id: "relay".to_owned(),
            needs: relay_needs_recipient
                .then(|| "recipient-one".to_owned())
                .into_iter()
                .collect(),
            ..RenderedJob::default()
        };
        let producer = RenderedJob {
            id: velnor_model::PRIVATE_SOURCES_JOB.to_string(),
            needs: vec!["relay".to_owned()],
            ..RenderedJob::default()
        };
        RenderedWorkflow {
            jobs: vec![
                producer,
                relay,
                recipient("recipient-one"),
                recipient("recipient-two"),
            ],
        }
    }

    #[test]
    fn private_sources_cycle_names_the_recipient_dependency_path() {
        let Err(violations) = check_rules(&workflow(true)) else {
            unreachable!("a producer that needs a recipient must be refused")
        };

        assert!(violations.iter().any(|violation| {
            violation.job == velnor_model::PRIVATE_SOURCES_JOB_NAME
                && violation.rule
                    == Rule::PrivateSourcesCycle(vec![
                        velnor_model::PRIVATE_SOURCES_JOB_NAME.to_owned(),
                        "relay".to_owned(),
                        "recipient-one".to_owned(),
                    ])
        }));
    }

    #[test]
    fn private_sources_without_a_recipient_dependency_passes() {
        let violations = check_rules(&workflow(false)).err().unwrap_or_default();
        assert!(
            !violations
                .iter()
                .any(|violation| matches!(violation.rule, Rule::PrivateSourcesCycle(_))),
            "{violations:?}"
        );
    }

    #[test]
    fn duplicate_job_ids_and_artifact_names_are_refused() {
        let job = |id: &str, art: &str| RenderedJob {
            id: id.to_owned(),
            timeout_minutes: 30,
            steps: vec![RenderedStep {
                name: format!("Upload {art}"),
                uses: Some(crate::steps::UPLOAD_ARTIFACT.to_owned()),
                with: vec![("name".to_owned(), Value::Text(art.to_owned()))],
                ..RenderedStep::generated()
            }],
            ..RenderedJob::default()
        };
        let distinct = RenderedWorkflow {
            jobs: vec![job("build-one", "art-one"), job("build-two", "art-two")],
        };
        assert_eq!(check_rules(&distinct), Ok(()));

        let dup = RenderedWorkflow {
            jobs: vec![
                job("build-one", "shared-art"),
                job("build-one", "shared-art"),
            ],
        };
        let Err(violations) = check_rules(&dup) else {
            unreachable!("duplicate job id and artifact name must be refused");
        };
        assert!(
            violations
                .iter()
                .any(|violation| violation.rule == Rule::DuplicateJobId("build-one".to_owned()))
        );
        assert!(violations.iter().any(|violation| {
            violation.rule == Rule::DuplicateArtifactName("shared-art".to_owned())
        }));

        let case_dup = RenderedWorkflow {
            jobs: vec![job("build-App", "art-a"), job("build-app", "art-b")],
        };
        let Err(case_violations) = check_rules(&case_dup) else {
            unreachable!("case-insensitive duplicate job id must be refused");
        };
        assert!(
            case_violations
                .iter()
                .any(|violation| violation.rule == Rule::DuplicateJobId("build-app".to_owned()))
        );
    }
}

/// `v30.0` soundness guards on a rendered job: no `sccache` compiler wrapper,
/// no `prettier`, no `gitleaks` without `--ignore-gitleaks-allow`, a bounded
/// timeout, and the Oxc thread/soundness environment on jobs that run
/// `oxlint`/`tsrs`.
fn soundness_violations(job: &RenderedJob) -> Vec<RuleViolation> {
    let mut found = Vec::new();
    let mut push = |step: usize, rule: Rule| {
        found.push(RuleViolation {
            job: job.id.clone(),
            step,
            rule,
        });
    };
    if job.timeout_minutes > 1440 || (job.timeout_minutes == 0 && !job.steps.is_empty()) {
        push(0, Rule::TimeoutOutOfRange(job.timeout_minutes));
    }
    if env_has_sccache(&job.env) {
        push(0, Rule::SccacheWrapper { job_level: true });
    }
    if job_runs_oxlint(job) {
        for (key, wanted) in [
            ("TSRS_FAST", "0"),
            ("OXLINT_THREADS", "4"),
            ("RAYON_NUM_THREADS", "4"),
        ] {
            if env_value(&job.env, key).as_deref() != Some(wanted) {
                push(0, Rule::MissingTsrsSoundness(key));
            }
        }
    }
    for (index, step) in job.steps.iter().enumerate() {
        if env_has_sccache(&step.env) {
            push(index, Rule::SccacheWrapper { job_level: false });
        }
        let Some(run) = step.run.as_deref() else {
            continue;
        };
        if run_has_sccache(run) {
            push(index, Rule::SccacheWrapper { job_level: false });
        }
        if mentions_word(run, "prettier") {
            push(index, Rule::PrettierFormatter);
        }
        if gitleaks_scan(run)
            && (!run.contains("--ignore-gitleaks-allow") || diff_only_gitleaks(run))
        {
            push(index, Rule::GitleaksWithoutIgnoreAllow);
        }
    }
    found
}

fn job_runs_oxlint(job: &RenderedJob) -> bool {
    job.steps.iter().any(|step| {
        step.run.as_deref().is_some_and(|run| {
            ["tsrs", "oxlint", "oxlint-tsgolint"]
                .iter()
                .any(|word| mentions_word(run, word))
        })
    })
}

fn env_has_sccache(env: &[(String, Value)]) -> bool {
    env.iter().any(|(key, value)| {
        let upper = key.to_ascii_uppercase();
        (upper == "RUSTC_WRAPPER" || upper == "RUSTC_WORKSPACE_WRAPPER")
            && is_sccache_value(&env_text(value))
    })
}

fn run_has_sccache(run: &str) -> bool {
    let lower = run.to_ascii_lowercase();
    [
        "rustc_wrapper=sccache",
        "rustc_wrapper=\"sccache",
        "rustc_wrapper='sccache",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

fn is_sccache_value(value: &str) -> bool {
    value
        .split_whitespace()
        .next()
        .and_then(|program| program.rsplit('/').next())
        .is_some_and(|name| {
            name.eq_ignore_ascii_case("sccache") || name.eq_ignore_ascii_case("sccache.exe")
        })
}

fn env_text(value: &Value) -> String {
    match value {
        Value::Text(text) | Value::Expr(text) | Value::BoundedExpr { text, .. } => text.clone(),
        Value::Int(number) => number.to_string(),
        Value::Bool(flag) => flag.to_string(),
    }
}

fn env_value(env: &[(String, Value)], key: &str) -> Option<String> {
    env.iter()
        .find(|(name, _)| name == key)
        .map(|(_, value)| env_text(value))
}

fn mentions_word(command: &str, word: &str) -> bool {
    command
        .split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '/' | '.')))
        .any(|token| {
            token == word
                || token
                    .rsplit('/')
                    .next()
                    .is_some_and(|name| name == word || name.starts_with(&format!("{word}-")))
        })
}

#[cfg(test)]
mod soundness_tests {
    use crate::rules::{RenderedJob, RenderedStep, RenderedWorkflow, Rule, Value, check_rules};

    fn job(id: &str, env: Vec<(&str, &str)>, run: &str) -> RenderedJob {
        RenderedJob {
            id: id.to_owned(),
            timeout_minutes: 30,
            env: env
                .into_iter()
                .map(|(key, value)| (key.to_owned(), Value::Text(value.to_owned())))
                .collect(),
            steps: vec![RenderedStep {
                name: "Step".to_owned(),
                run: Some(run.to_owned()),
                ..RenderedStep::generated()
            }],
            ..RenderedJob::default()
        }
    }

    fn rules_of(job: RenderedJob) -> Vec<Rule> {
        match check_rules(&RenderedWorkflow { jobs: vec![job] }) {
            Ok(()) => Vec::new(),
            Err(violations) => violations
                .into_iter()
                .map(|violation| violation.rule)
                .collect(),
        }
    }

    #[test]
    fn sccache_wrapper_in_env_or_run_is_refused() {
        assert_eq!(
            rules_of(job("j", vec![("RUSTC_WRAPPER", "sccache")], "cargo clippy")),
            vec![Rule::SccacheWrapper { job_level: true }]
        );
        assert_eq!(
            rules_of(job("j", vec![], "RUSTC_WRAPPER=sccache cargo test")),
            vec![Rule::SccacheWrapper { job_level: false }]
        );
        assert_eq!(
            rules_of(job("j", vec![("RUSTC_WRAPPER", "mbx")], "cargo test")),
            Vec::new()
        );
    }

    #[test]
    fn prettier_and_unhardened_gitleaks_are_refused() {
        assert_eq!(
            rules_of(job("j", vec![], "bunx prettier --check .")),
            vec![Rule::PrettierFormatter]
        );
        assert_eq!(
            rules_of(job("j", vec![], "gitleaks detect --source .")),
            vec![Rule::GitleaksWithoutIgnoreAllow]
        );
        assert_eq!(
            rules_of(job(
                "j",
                vec![],
                "gitleaks detect --source . --ignore-gitleaks-allow"
            )),
            Vec::new()
        );
        assert_eq!(
            rules_of(job(
                "j",
                vec![],
                "gitleaks detect --diff HEAD~1 --ignore-gitleaks-allow"
            )),
            vec![Rule::GitleaksWithoutIgnoreAllow]
        );
    }

    #[test]
    fn oxlint_and_tsrs_jobs_need_the_thread_and_soundness_env() {
        let running = "bunx oxlint --threads=4 .";
        let missing: Vec<Rule> = rules_of(job("j", vec![], running));
        assert_eq!(
            missing,
            vec![
                Rule::MissingTsrsSoundness("TSRS_FAST"),
                Rule::MissingTsrsSoundness("OXLINT_THREADS"),
                Rule::MissingTsrsSoundness("RAYON_NUM_THREADS"),
            ]
        );
        let env = vec![
            ("TSRS_FAST", "0"),
            ("OXLINT_THREADS", "4"),
            ("RAYON_NUM_THREADS", "4"),
        ];
        assert_eq!(rules_of(job("j", env, running)), Vec::new());
    }

    #[test]
    fn timeout_over_a_day_is_refused() {
        let mut producer = job("producer", vec![], "echo ok");
        producer.timeout_minutes = 375;
        assert_eq!(rules_of(producer), Vec::new());
        let mut long = job("long", vec![], "echo ok");
        long.timeout_minutes = 1441;
        assert_eq!(rules_of(long), vec![Rule::TimeoutOutOfRange(1441)]);
        let mut zero = job("zero", vec![], "echo ok");
        zero.timeout_minutes = 0;
        assert_eq!(rules_of(zero), vec![Rule::TimeoutOutOfRange(0)]);
        assert!(
            crate::rules::check_rules(&crate::rules::RenderedWorkflow {
                jobs: vec![crate::rules::RenderedJob::default()],
            })
            .is_ok()
        );
    }
}

/// True when a gitleaks command asks for a diff-only scan (`--diff`, `--staged`,
/// `--pre-commit`); `--diff-merges` is a git log option and does not count.
fn diff_only_gitleaks(command: &str) -> bool {
    command.split_whitespace().any(|token| {
        let token = token.trim_matches(|c| c == '"' || c == '\'');
        token == "--diff"
            || token == "--staged"
            || token == "--pre-commit"
            || token.starts_with("--diff=")
    })
}

/// True when a command actually runs a gitleaks scan, not `gitleaks version`.
fn gitleaks_scan(command: &str) -> bool {
    let mut tokens = command
        .split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '/' | '.' | '=')))
        .filter(|token| !token.is_empty());
    while let Some(token) = tokens.next() {
        if token == "gitleaks" || token.ends_with("/gitleaks") {
            return tokens.next().is_some_and(|next| {
                matches!(next, "git" | "dir" | "detect" | "protect" | "stdin")
            });
        }
    }
    false
}
