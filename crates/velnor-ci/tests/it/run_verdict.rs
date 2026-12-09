// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_ci::github::run_jobs_path;
use velnor_ci::run_verdict::{
    RequiredCheck, budget_job_breached, latest_jobs, measurable_conclusion, required_job_passed,
    run_passed,
};

use crate::support::{FakeGitHub, repo, required, required_jobs};

mod pages;

const RUN: u64 = 77;

type Row<'a> = (Option<&'a str>, Vec<(&'a str, &'a str)>, bool);

fn fake_with(entries: &[(&str, &str)]) -> FakeGitHub {
    let mut fake = FakeGitHub::default();
    fake.respond(run_jobs_path(&repo(), RUN, 1), &required_jobs(entries));
    fake
}

#[test]
fn run_passed_needs_a_completed_run_whose_required_jobs_all_succeeded() {
    let completed = Some("completed");
    let rows: Vec<Row<'_>> = vec![
        (completed, vec![("Required", "success")], true),
        (
            completed,
            vec![("Cache", "failure"), ("Required", "success")],
            true,
        ),
        (
            completed,
            vec![("Required", "success"), ("Required", "success")],
            true,
        ),
        (completed, vec![("Required", "failure")], false),
        (
            completed,
            vec![("Required", "skipped"), ("rust-root", "success")],
            false,
        ),
        (completed, vec![("Required", "cancelled")], false),
        (
            completed,
            vec![("Required (ignored event)", "success")],
            false,
        ),
        (completed, vec![("Required of CI", "success")], false),
        (
            completed,
            vec![("Required", "success"), ("Required", "failure")],
            false,
        ),
        (
            completed,
            vec![("Required", "failure"), ("Required", "success")],
            false,
        ),
        (completed, vec![("Cache", "success")], false),
        (completed, vec![], false),
        (Some("in_progress"), vec![("Required", "success")], false),
        (None, vec![("Required", "success")], false),
    ];
    for (status, entries, expected) in rows {
        let passed = run_passed(&fake_with(&entries), &repo(), RUN, status, &required());
        assert_eq!(passed, expected, "{status:?} {entries:?}");
    }
}

#[test]
fn a_failed_jobs_lookup_is_not_a_pass() {
    let nothing = FakeGitHub::default();
    assert!(!run_passed(
        &nothing,
        &repo(),
        RUN,
        Some("completed"),
        &required()
    ));
    assert!(!required_job_passed(&nothing, &repo(), RUN, &required()));
}

#[test]
fn the_jobs_alone_decide_for_a_run_that_is_still_going() {
    let fake = fake_with(&[("Cache", "failure"), ("Required", "success")]);
    assert!(required_job_passed(&fake, &repo(), RUN, &required()));
}

#[test]
fn a_custom_required_name_is_honored_by_run_passed() {
    let fake = fake_with(&[("Gate", "success"), ("Required", "failure")]);
    let passed = |name: &RequiredCheck| run_passed(&fake, &repo(), RUN, Some("completed"), name);
    assert!(passed(&RequiredCheck::named(Some("Gate"))));
    assert!(!passed(&required()));
}

#[test]
fn the_required_check_defaults_to_required_and_keeps_any_other_name() {
    let name = |value: Option<&str>| RequiredCheck::named(value).as_str().to_owned();
    assert_eq!(name(None), "Required");
    assert_eq!(name(Some("")), "Required");
    assert_eq!(name(Some("Gate")), "Gate");
    assert_eq!(name(Some(" ")), " ");
    assert_eq!(name(Some("required")), "required");
    assert_eq!(name(Some(" Required")), " Required");
}

#[test]
fn a_failed_speed_budget_job_is_a_breach_and_an_advisory_failure_is_not() {
    let rows: Vec<(Vec<(&str, &str)>, bool)> = vec![
        (
            vec![("Required", "success"), ("Speed budget", "failure")],
            true,
        ),
        (
            vec![("Required", "success"), ("Speed budget (full)", "failure")],
            true,
        ),
        (
            vec![
                ("Required", "success"),
                ("Speed budget (affected)", "failure"),
            ],
            true,
        ),
        (
            vec![("Required", "success"), ("Speed budget (none)", "failure")],
            true,
        ),
        (
            vec![("Required", "success"), ("Speed budget", "success")],
            false,
        ),
        (
            vec![("Required", "success"), ("Speed budget", "skipped")],
            false,
        ),
        (vec![("Required", "success"), ("Cache", "failure")], false),
        (
            vec![("Required", "success"), ("Speed budget extra", "failure")],
            false,
        ),
        (
            vec![("Required", "success"), ("Speed budget (other)", "failure")],
            true,
        ),
        (
            vec![("Required", "success"), ("Speed budget (full) ", "failure")],
            false,
        ),
        (vec![("Required", "success")], false),
    ];
    for (entries, expected) in rows {
        let jobs = latest_jobs(&fake_with(&entries), &repo(), RUN)
            .unwrap_or_else(|| unreachable!("{entries:?}"));
        assert_eq!(budget_job_breached(&jobs), expected, "{entries:?}");
    }
}

#[test]
fn only_a_run_that_concluded_success_or_failure_is_measurable() {
    for conclusion in ["success", "failure"] {
        assert!(measurable_conclusion(Some(conclusion)), "{conclusion}");
    }
    for conclusion in [
        "cancelled",
        "timed_out",
        "skipped",
        "neutral",
        "action_required",
        "stale",
        "startup_failure",
        "",
    ] {
        assert!(!measurable_conclusion(Some(conclusion)), "{conclusion}");
    }
    assert!(!measurable_conclusion(None));
}
