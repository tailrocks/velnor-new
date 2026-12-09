// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::*;

const SHAPES: &[(&str, &[&str], Option<&str>)] = &[
    (
        "lint-test",
        &["rust-plan", "rust-lint", "policy"],
        Some("rust-test"),
    ),
    (
        "groups",
        &["rust-plan", "rust-lint", "policy"],
        Some("rust-test"),
    ),
    ("one-job", &["rust", "policy"], None),
];

fn shaped(shape: &str) -> Result<Json, Box<dyn Error>> {
    workflow(AT, &format!("pr_ci = \"label\"\nshape = \"{shape}\"\n"))
}

#[test]
fn an_unlabeled_base_change_edit_is_a_real_run_that_never_carries_an_earlier_verdict() -> TestResult
{
    for (shape, quick, _) in SHAPES {
        let tree = shaped(shape)?;
        let (results, verdict) = outcome(&tree, &edited(true, &[]), &[])?;
        assert!(verdict.passed, "{shape}");
        assert!(
            !verdict.steps.iter().any(|step| step == CARRY_VERDICT_STEP),
            "{shape}: {:?}",
            verdict.steps
        );
        for job in *quick {
            assert_eq!(results[*job], "success", "{shape} {job}");
        }
    }
    Ok(())
}

#[test]
fn an_unlabeled_base_change_edit_fails_required_whenever_one_of_its_own_quick_jobs_fails()
-> TestResult {
    for (shape, quick, _) in SHAPES {
        let tree = shaped(shape)?;
        for failing in *quick {
            let (results, verdict) = outcome(&tree, &edited(true, &[]), &[failing])?;
            assert_eq!(results[*failing], "failure", "{shape} {failing}");
            assert!(!verdict.passed, "{shape} {failing}: {:?}", verdict.steps);
            assert!(
                !verdict.steps.iter().any(|step| step == CARRY_VERDICT_STEP),
                "{shape} {failing}"
            );
        }
    }
    Ok(())
}

#[test]
fn an_unlabeled_base_change_edit_runs_and_skips_the_same_jobs_as_an_unlabeled_push() -> TestResult {
    for (shape, _, full) in SHAPES {
        let tree = shaped(shape)?;
        let (edit, _) = outcome(&tree, &edited(true, &[]), &[])?;
        let (push, _) = outcome(&tree, &pull(false, &[]), &[])?;
        assert_eq!(edit, push, "{shape}");
        if let Some(full) = full {
            assert_eq!(edit[*full], "skipped", "{shape} {full}");
        }
    }
    Ok(())
}
