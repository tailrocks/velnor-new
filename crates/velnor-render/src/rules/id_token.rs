// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{
    RenderedJob, RenderedStep, RenderedWorkflow, Rule, RuleViolation, SETUP_VELNOR_ACTION,
};
use crate::helper_integrity::{INSTALL_RUN, INVOCATION_PREFIX, RESOLVE_RUN};
use crate::mbx_grant::GRANT_STEP;

const GRANT_COMMAND: &str = "mbx-grant ";

fn holds_id_token(job: &RenderedJob) -> bool {
    job.permissions
        .iter()
        .any(|(scope, access)| scope == "id-token" && access == "write")
}

fn is_grant(step: &RenderedStep) -> bool {
    step.id.as_deref() == Some(GRANT_STEP)
        && step.run.as_deref().is_some_and(|run| {
            run.strip_prefix(INVOCATION_PREFIX)
                .or_else(|| run.strip_prefix("velnor-ci "))
                .is_some_and(|command| command.starts_with(GRANT_COMMAND))
        })
}

fn is_setup(step: &RenderedStep) -> bool {
    step.uses
        .as_deref()
        .is_some_and(|uses| uses.split('@').next() == Some(SETUP_VELNOR_ACTION))
        || step
            .run
            .as_deref()
            .is_some_and(|run| run == RESOLVE_RUN || run == INSTALL_RUN)
}

pub(crate) fn check(workflow: &RenderedWorkflow) -> Result<(), Vec<RuleViolation>> {
    let violations: Vec<RuleViolation> = workflow
        .jobs
        .iter()
        .filter(|job| holds_id_token(job))
        .flat_map(|job| {
            job.steps
                .iter()
                .enumerate()
                .filter(|(_, step)| !is_setup(step) && !is_grant(step))
                .map(|(index, _)| RuleViolation {
                    job: job.id.clone(),
                    step: index,
                    rule: Rule::IdTokenJobRunsOnlyTheGrant,
                })
        })
        .collect();
    if violations.is_empty() {
        Ok(())
    } else {
        Err(violations)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(name: &str, run: &str) -> RenderedStep {
        RenderedStep {
            name: name.to_owned(),
            run: Some(run.to_owned()),
            ..RenderedStep::generated()
        }
    }

    fn job(permission: &str, steps: Vec<RenderedStep>) -> RenderedWorkflow {
        RenderedWorkflow {
            jobs: vec![RenderedJob {
                id: "j".to_owned(),
                permissions: vec![("id-token".to_owned(), permission.to_owned())],
                steps,
                ..RenderedJob::default()
            }],
        }
    }

    fn grant() -> RenderedStep {
        RenderedStep {
            id: Some(GRANT_STEP.to_owned()),
            ..step("grant", ". \"$VELNOR_EXEC\" mbx-grant --audience mbx-cache")
        }
    }

    fn setup() -> RenderedStep {
        RenderedStep {
            uses: Some(format!("{SETUP_VELNOR_ACTION}@{}", "a".repeat(40))),
            run: None,
            ..RenderedStep::generated()
        }
    }

    #[test]
    fn the_setup_action_and_the_grant_pass() {
        let steps = vec![
            step("Resolve", RESOLVE_RUN),
            setup(),
            step("Launch", INSTALL_RUN),
            grant(),
        ];
        assert_eq!(check(&job("write", steps)), Ok(()));
    }

    #[test]
    fn a_repository_code_step_in_an_id_token_job_is_refused() {
        let steps = vec![setup(), grant(), step("build", "cargo build")];
        let refused = check(&job("write", steps)).expect_err("a build next to id-token");
        assert_eq!(
            refused,
            vec![RuleViolation {
                job: "j".to_owned(),
                step: 2,
                rule: Rule::IdTokenJobRunsOnlyTheGrant,
            }]
        );
    }

    #[test]
    fn a_step_that_only_borrows_the_grant_id_or_name_is_refused() {
        let impostor = RenderedStep {
            id: Some(GRANT_STEP.to_owned()),
            ..step("grant", "cargo run")
        };
        assert!(check(&job("write", vec![impostor])).is_err());
        assert!(check(&job("write", vec![step("Resolve", "cargo run")])).is_err());
    }

    #[test]
    fn a_job_without_id_token_write_is_not_checked() {
        assert_eq!(
            check(&job("read", vec![step("build", "cargo build")])),
            Ok(())
        );
    }
}
