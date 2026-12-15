// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::release_tools::{AUTO_INSTALL_ENV, INSTALL, ISOLATION_ENV};
use crate::rules::{
    MISE_ACTION, RenderedJob, RenderedStep, RenderedWorkflow, Rule, RuleViolation, Value,
    holds_app_token,
};

const CHECKOUT_ACTION: &str = "actions/checkout";
const OFF: &[&str] = &[
    "install",
    "cache",
    "env",
    "export_path",
    "add_shims_to_path",
];
const ALLOWED_ACTION_INPUTS: &[&str] = &[
    "version",
    "sha256",
    "working_directory",
    "install",
    "cache",
    "env",
    "export_path",
    "add_shims_to_path",
];

fn uses(step: &RenderedStep, action: &str) -> bool {
    step.uses
        .as_deref()
        .is_some_and(|used| used.split('@').next() == Some(action))
}

fn works_on_repository_code(job: &RenderedJob) -> bool {
    job.steps.iter().any(|step| uses(step, CHECKOUT_ACTION)) || holds_app_token(job)
}

fn input<'a>(step: &'a RenderedStep, name: &str) -> Option<&'a Value> {
    let mut matches = step
        .with
        .iter()
        .filter(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value);
    let first = matches.next()?;
    matches.next().is_none().then_some(first)
}

pub(crate) fn isolated_action(step: &RenderedStep) -> bool {
    let allowed_keys = step.with.iter().all(|(key, _)| {
        ALLOWED_ACTION_INPUTS
            .iter()
            .any(|allowed| key.eq_ignore_ascii_case(allowed))
    });
    let no_duplicates = step.with.iter().enumerate().all(|(index, (key, _))| {
        !step.with[..index]
            .iter()
            .any(|(earlier, _)| earlier.eq_ignore_ascii_case(key))
    });
    let has_version_and_sha256 = match (input(step, "version"), input(step, "sha256")) {
        (Some(Value::Text(ver)), Some(Value::Text(digest))) => {
            !ver.trim().is_empty() && !digest.trim().is_empty()
        }
        (Some(Value::Text(ver)), Some(Value::Expr(expr))) => {
            !ver.trim().is_empty()
                && crate::mise_digest::mise_sha256_input(ver)
                    .is_ok_and(|expected| expected == Value::Expr(expr.clone()))
        }
        _ => false,
    };
    allowed_keys
        && no_duplicates
        && has_version_and_sha256
        && OFF
            .iter()
            .all(|name| input(step, name) == Some(&Value::Bool(false)))
        && input(step, "working_directory") == Some(&Value::Expr("${{ runner.temp }}".to_owned()))
}

fn runs_mise(step: &RenderedStep) -> bool {
    step.run.as_deref().is_some_and(|run| {
        run == INSTALL
            || crate::token_commands::rules(run).contains(&Rule::MiseReadsRepositoryConfig)
    })
}

pub(crate) fn overrides_isolation(step: &RenderedStep) -> bool {
    if step.run.as_deref() == Some(INSTALL) {
        return false;
    }
    step.env.iter().any(|(key, _)| isolation_variable(key))
        || step.run.as_deref().is_some_and(appends_isolation_variable)
}

fn isolation_variable(name: &str) -> bool {
    name.eq_ignore_ascii_case(AUTO_INSTALL_ENV)
        || ISOLATION_ENV
            .iter()
            .any(|var| name.eq_ignore_ascii_case(var))
}

fn appends_isolation_variable(run: &str) -> bool {
    run.contains("$GITHUB_ENV")
        && run.contains(">>")
        && ISOLATION_ENV
            .into_iter()
            .chain([AUTO_INSTALL_ENV])
            .any(|name| run.contains(&format!("{name}=")))
}

fn breaks(step: &RenderedStep) -> bool {
    if overrides_isolation(step) {
        return true;
    }
    if uses(step, MISE_ACTION) {
        return !isolated_action(step);
    }
    step.run.as_deref().is_some_and(|run| {
        run != INSTALL
            && crate::token_commands::rules(run).contains(&Rule::MiseReadsRepositoryConfig)
    })
}

fn names_mise(step: &RenderedStep) -> bool {
    uses(step, MISE_ACTION) || runs_mise(step)
}

pub(crate) fn sets_isolation(job: &RenderedJob) -> bool {
    let sets = |name: &str, text: &str| {
        job.env
            .iter()
            .any(|(key, value)| key == name && *value == Value::Text(text.to_owned()))
    };
    ISOLATION_ENV.iter().all(|name| sets(name, "1")) && sets(AUTO_INSTALL_ENV, "0")
}

fn violation(job: &RenderedJob, step: usize) -> RuleViolation {
    RuleViolation {
        job: job.id.clone(),
        step,
        rule: Rule::MiseLoadsRepositoryConfigInBuildJob,
    }
}

pub(crate) fn violations(workflow: &RenderedWorkflow) -> Vec<RuleViolation> {
    workflow
        .jobs
        .iter()
        .filter(|job| works_on_repository_code(job) && job.steps.iter().any(names_mise))
        .flat_map(|job| {
            let missing = (!sets_isolation(job)).then(|| violation(job, 0));
            let broken = job
                .steps
                .iter()
                .enumerate()
                .filter(|(_, step)| breaks(step))
                .map(|(index, _)| violation(job, index));
            missing.into_iter().chain(broken)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::release_tools::isolation_env;

    fn job(overriding: &str, run: &str) -> RenderedWorkflow {
        RenderedWorkflow {
            jobs: vec![RenderedJob {
                id: "build-app".to_owned(),
                env: isolation_env(),
                steps: vec![
                    RenderedStep {
                        uses: Some("actions/checkout@v4".to_owned()),
                        ..RenderedStep::generated()
                    },
                    RenderedStep {
                        env: vec![(overriding.to_owned(), Value::Text("false".to_owned()))],
                        run: Some(run.to_owned()),
                        ..RenderedStep::generated()
                    },
                    RenderedStep {
                        run: Some(INSTALL.to_owned()),
                        ..RenderedStep::generated()
                    },
                ],
                ..RenderedJob::default()
            }],
        }
    }

    #[test]
    fn a_step_other_than_the_install_step_cannot_override_the_isolation_variables() {
        let isolated = "mise --no-config --no-env --no-hooks exec rust -- cargo build";
        for name in ISOLATION_ENV.into_iter().chain([AUTO_INSTALL_ENV]) {
            assert_eq!(violations(&job(name, isolated)).len(), 1, "{name}");
        }
        assert_eq!(violations(&job("OTHER", isolated)).len(), 0);
    }

    #[test]
    fn a_step_cannot_append_isolation_overrides_to_github_env() {
        for name in ISOLATION_ENV.into_iter().chain([AUTO_INSTALL_ENV]) {
            let command = format!("echo '{name}=0' >> \"$GITHUB_ENV\"");
            assert_eq!(violations(&job("OTHER", &command)).len(), 1, "{name}");
        }
        assert_eq!(
            violations(&job("OTHER", "echo 'UNRELATED=value' >> \"$GITHUB_ENV\"")).len(),
            0
        );
    }
}
