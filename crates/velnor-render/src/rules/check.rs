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
