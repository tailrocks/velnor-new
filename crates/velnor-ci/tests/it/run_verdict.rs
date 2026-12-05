// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_ci::github::run_jobs_path;
use velnor_ci::run_verdict::{measurable_conclusion, required_job_passed, run_passed};

use crate::support::{FakeGitHub, repo, required_jobs};

const RUN: u64 = 77;

fn fake_with(jobs: Option<String>) -> FakeGitHub {
    let mut fake = FakeGitHub::default();
    if let Some(body) = jobs {
        fake.respond(run_jobs_path(&repo(), RUN, 1), &body);
    }
    fake
}

fn jobs(entries: &[(&str, &str)]) -> Option<String> {
    Some(required_jobs(entries))
}

#[test]
fn run_passed_needs_a_completed_run_whose_required_jobs_all_succeeded() {
    let completed = Some("completed");
    let rows = vec![
        (completed, jobs(&[("Required", "success")]), true),
        (
            completed,
            jobs(&[("Cache", "failure"), ("Required", "success")]),
            true,
        ),
        (
            completed,
            jobs(&[("Required", "success"), ("Required", "success")]),
            true,
        ),
        (completed, jobs(&[("Required", "failure")]), false),
        (
            completed,
            jobs(&[("Required", "skipped"), ("rust-root", "success")]),
            false,
        ),
        (completed, jobs(&[("Required", "cancelled")]), false),
        (
            completed,
            jobs(&[("Required (ignored event)", "success")]),
            false,
        ),
        (completed, jobs(&[("Required of CI", "success")]), false),
        (
            completed,
            jobs(&[("Required", "success"), ("Required", "failure")]),
            false,
        ),
        (
            completed,
            jobs(&[("Required", "failure"), ("Required", "success")]),
            false,
        ),
        (completed, jobs(&[("Cache", "success")]), false),
        (completed, jobs(&[]), false),
        (completed, None, false),
        (Some("in_progress"), jobs(&[("Required", "success")]), false),
        (None, jobs(&[("Required", "success")]), false),
    ];
    for (status, body, expected) in rows {
        let passed = run_passed(&fake_with(body.clone()), &repo(), RUN, status, "Required");
        assert_eq!(passed, expected, "{status:?} {body:?}");
    }
}

#[test]
fn the_jobs_alone_decide_for_a_run_that_is_still_going() {
    let body = jobs(&[("Cache", "failure"), ("Required", "success")]);
    assert!(required_job_passed(
        &fake_with(body),
        &repo(),
        RUN,
        "Required"
    ));
}

#[test]
fn a_custom_required_name_is_honored_by_run_passed() {
    let passed = |name| {
        run_passed(
            &fake_with(jobs(&[("Gate", "success"), ("Required", "failure")])),
            &repo(),
            RUN,
            Some("completed"),
            name,
        )
    };
    assert!(passed("Gate"));
    assert!(!passed("Required"));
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

fn filled(prefix: &str, extra: &[(&str, &str)]) -> String {
    let names: Vec<String> = (0..100 - extra.len())
        .map(|n| format!("{prefix}-{n}"))
        .collect();
    let mut entries: Vec<(&str, &str)> = names.iter().map(|n| (n.as_str(), "success")).collect();
    entries.extend_from_slice(extra);
    required_jobs(&entries)
}

fn pages(bodies: &[String]) -> FakeGitHub {
    let mut fake = FakeGitHub::default();
    for (index, body) in bodies.iter().enumerate() {
        let page = u32::try_from(index + 1).unwrap_or_default();
        fake.respond(run_jobs_path(&repo(), RUN, page), body);
    }
    fake
}

fn passed(fake: &FakeGitHub) -> bool {
    required_job_passed(fake, &repo(), RUN, "Required")
}

#[test]
fn every_page_of_jobs_is_read_before_the_verdict() {
    let later = pages(&[
        filled("first", &[]),
        required_jobs(&[("Required", "success")]),
    ]);
    assert!(passed(&later));
    let failed_later = pages(&[
        filled("first", &[("Required", "success")]),
        required_jobs(&[("Required", "failure")]),
    ]);
    assert!(!passed(&failed_later));
}

#[test]
fn the_fifth_page_is_read_when_it_is_short() {
    let mut bodies: Vec<String> = (0..4).map(|n| filled(&format!("p{n}"), &[])).collect();
    bodies.push(required_jobs(&[("Required", "success")]));
    assert!(passed(&pages(&bodies)));
    let mut early: Vec<String> = (0..4).map(|n| filled(&format!("p{n}"), &[])).collect();
    early[0] = filled("p0", &[("Required", "success")]);
    early.push(required_jobs(&[("Cache", "success")]));
    assert!(passed(&pages(&early)));
}

#[test]
fn a_run_with_more_than_five_pages_of_jobs_fails_closed() {
    let mut bodies: Vec<String> = (0..5).map(|n| filled(&format!("p{n}"), &[])).collect();
    bodies[0] = filled("p0", &[("Required", "success")]);
    bodies.push(required_jobs(&[("Required", "success")]));
    assert!(!passed(&pages(&bodies)));
}
