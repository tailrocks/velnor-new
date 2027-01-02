// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::rules::{RenderedStep, Value};

pub(crate) fn guard_private_cache_save(
    steps: &mut Vec<RenderedStep>,
    id: String,
    fail_unavailable: bool,
) {
    let Some(index) = steps
        .iter()
        .position(|step| step.uses.as_deref() == Some(crate::steps::CACHE_SAVE))
    else {
        steps.push(RenderedStep {
            name: "Missing cache save for the private recheck to guard".to_owned(),
            ..RenderedStep::generated()
        });
        return;
    };
    let Some(save) = steps.get_mut(index) else {
        return;
    };
    let condition = save.condition.clone();
    save.condition = crate::gate::all_conditions(
        save.condition.take(),
        Some(format!(
            "${{{{ steps.{id}.outputs.not_public == 'true' }}}}"
        )),
    );
    let save_condition = save.condition.clone();
    if let Some(record) = steps
        .iter_mut()
        .find(|step| step.name.starts_with("Record the ") && step.name.ends_with(" cache key"))
    {
        record.condition = save_condition;
    }
    let suffix = if fail_unavailable {
        " --fail-unavailable"
    } else {
        ""
    };
    steps.insert(
        index,
        RenderedStep {
            id: Some(id),
            name: "Recheck that the repository is not anonymously visible before saving the cache"
                .to_owned(),
            condition,
            env: vec![
                (
                    "VELNOR_API_URL".to_owned(),
                    Value::Expr("${{ github.api_url }}".to_owned()),
                ),
                (
                    "GITHUB_REPOSITORY".to_owned(),
                    Value::Expr("${{ github.repository }}".to_owned()),
                ),
            ],
            run: Some(format!("velnor-ci cache private-recheck{suffix}")),
            ..RenderedStep::generated()
        },
    );
}

#[cfg(test)]
mod tests {
    use super::guard_private_cache_save;
    use crate::rules::{RenderedJob, RenderedStep, RenderedWorkflow, Rule, check_rules};

    #[test]
    fn saved_key_recording_requires_the_visibility_recheck() {
        let mut steps = vec![
            RenderedStep {
                uses: Some(crate::steps::CACHE_SAVE.to_owned()),
                condition: Some("github.ref == 'refs/heads/main'".to_owned()),
                ..RenderedStep::generated()
            },
            RenderedStep {
                id: Some("target_key".to_owned()),
                name: "Record the target cache key".to_owned(),
                condition: Some("github.ref == 'refs/heads/main'".to_owned()),
                ..RenderedStep::generated()
            },
        ];

        guard_private_cache_save(&mut steps, "private_recheck".to_owned(), false);

        let expected = Some(
            "${{ (github.ref == 'refs/heads/main') && (steps.private_recheck.outputs.not_public == 'true') }}"
                .to_owned(),
        );
        assert_eq!(steps[1].condition, expected);
        assert_eq!(steps[2].condition, expected);
    }

    #[test]
    fn a_private_save_without_a_cache_save_step_fails_the_render_check() {
        let mut steps = vec![RenderedStep {
            run: Some("true".to_owned()),
            ..RenderedStep::generated()
        }];

        guard_private_cache_save(&mut steps, "private_recheck".to_owned(), false);

        let workflow = RenderedWorkflow {
            jobs: vec![RenderedJob {
                id: "job".to_owned(),
                timeout_minutes: 30,
                steps,
                ..RenderedJob::default()
            }],
        };
        let Err(violations) = check_rules(&workflow) else {
            unreachable!("an unguarded save must fail the render check")
        };
        assert_eq!(
            violations
                .iter()
                .map(|violation| (violation.step, &violation.rule))
                .collect::<Vec<_>>(),
            [(1, &Rule::NotExactlyOneOfRunAndUses)]
        );
    }
}
