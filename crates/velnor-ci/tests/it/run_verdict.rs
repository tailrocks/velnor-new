// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_ci::github::run_jobs_path;
use velnor_ci::run_verdict::{required_job_passed, run_passed};

use crate::support::{FakeGitHub, repo, required_jobs};

const RUN: u64 = 77;

fn fake_with(jobs: Option<String>) -> FakeGitHub {
    let mut fake = FakeGitHub::default();
    if let Some(body) = jobs {
        fake.respond(run_jobs_path(&repo(), RUN, 1), &body);
    }
    fake
}

#[test]
fn run_passed_is_true_only_for_success_or_failure_with_a_green_required_job() {
    let green = || {
        Some(required_jobs(&[
            ("Cache", "failure"),
            ("Required", "success"),
        ]))
    };
    let red = || {
        Some(required_jobs(&[
            ("Cache", "success"),
            ("Required", "failure"),
        ]))
    };
    let absent = || Some(required_jobs(&[("Cache", "failure")]));
    let completed = Some("completed");
    let mut rows = vec![
        (completed, Some("success"), None, true),
        (completed, Some("failure"), green(), true),
        (completed, Some("failure"), red(), false),
        (completed, Some("failure"), absent(), false),
        (completed, Some("failure"), None, false),
        (completed, None, green(), false),
        (Some("in_progress"), Some("success"), green(), false),
        (Some("in_progress"), Some("failure"), green(), false),
        (None, Some("success"), None, false),
    ];
    for other in ["cancelled", "skipped", "timed_out", "neutral"] {
        rows.push((completed, Some(other), green(), false));
    }
    for (status, conclusion, jobs, expected) in rows {
        let passed = run_passed(
            &fake_with(jobs),
            &repo(),
            RUN,
            status,
            conclusion,
            "Required",
        );
        assert_eq!(passed, expected, "{status:?} {conclusion:?}");
    }
}

#[test]
fn a_custom_required_name_is_honored_by_run_passed() {
    let jobs = || {
        Some(required_jobs(&[
            ("Gate", "success"),
            ("Required", "failure"),
        ]))
    };
    let passed = |name| {
        run_passed(
            &fake_with(jobs()),
            &repo(),
            RUN,
            Some("completed"),
            Some("failure"),
            name,
        )
    };
    assert!(passed("Gate"));
    assert!(!passed("Required"));
}

fn full_page(prefix: &str) -> String {
    let names: Vec<String> = (0..100).map(|n| format!("{prefix}-{n}")).collect();
    let entries: Vec<(&str, &str)> = names.iter().map(|n| (n.as_str(), "success")).collect();
    required_jobs(&entries)
}

#[test]
fn required_job_passed_finds_the_job_on_a_later_page() {
    let mut fake = FakeGitHub::default();
    fake.respond(run_jobs_path(&repo(), RUN, 1), &full_page("first"));
    fake.respond(
        run_jobs_path(&repo(), RUN, 2),
        &required_jobs(&[("Required", "success")]),
    );
    assert!(required_job_passed(&fake, &repo(), RUN, "Required"));
}

#[test]
fn a_run_with_more_than_five_pages_of_jobs_is_not_searched_so_the_verdict_fails_closed() {
    let mut fake = FakeGitHub::default();
    for page in 1..=5 {
        fake.respond(run_jobs_path(&repo(), RUN, page), &full_page("filler"));
    }
    fake.respond(
        run_jobs_path(&repo(), RUN, 6),
        &required_jobs(&[("Required", "success")]),
    );
    assert!(!required_job_passed(&fake, &repo(), RUN, "Required"));
}
