use super::*;
use crate::support::required_jobs;
use velnor_ci::github::run_jobs_path;
use velnor_ci::run_verdict::RequiredCheck;

fn concluded(conclusion: &str, latest: &[(&str, &str)]) -> FakeGitHub {
    let run = RUN.replace(
        "\"conclusion\": \"success\"",
        &format!("\"conclusion\": \"{conclusion}\""),
    );
    let mut fake = FakeGitHub::recorded();
    fake.respond(run_path(&repo(), RUN_ID), &run);
    fake.respond(run_jobs_path(&repo(), RUN_ID, 1), &required_jobs(latest));
    fake
}

#[test]
fn a_run_whose_required_jobs_all_succeeded_is_measured() {
    for (conclusion, latest) in [
        ("success", vec![("Required", "success")]),
        (
            "failure",
            vec![("Cache", "failure"), ("Required", "success")],
        ),
    ] {
        let fake = concluded(conclusion, &latest);
        let metrics = collect(&fake, &repo(), RUN_ID, false, &required())
            .unwrap_or_else(|e| unreachable!("{e}"));
        assert_eq!(metrics.run_id, RUN_ID, "{conclusion}");
        assert_eq!(metrics.jobs.len(), 3, "{conclusion}");
    }
}

#[test]
fn a_run_without_a_succeeded_required_job_is_refused_whatever_its_conclusion() {
    for (conclusion, latest) in [
        ("failure", vec![("Required", "failure")]),
        (
            "failure",
            vec![("Required", "success"), ("Required", "failure")],
        ),
        ("success", vec![("Required (ignored event)", "success")]),
        (
            "success",
            vec![("Required", "skipped"), ("rust-root", "success")],
        ),
        ("success", vec![("Required", "failure")]),
        ("success", vec![]),
    ] {
        let fake = concluded(conclusion, &latest);
        let message = error_text(collect(&fake, &repo(), RUN_ID, false, &required()));
        assert!(
            message.contains(conclusion) && message.contains("Required"),
            "{conclusion} {latest:?}: {message}"
        );
    }
}

#[test]
fn a_run_that_did_not_conclude_success_or_failure_is_refused_without_a_jobs_request() {
    for conclusion in [
        "cancelled",
        "timed_out",
        "skipped",
        "neutral",
        "action_required",
    ] {
        let fake = concluded(conclusion, &[("Required", "success")]);
        let message = error_text(collect(&fake, &repo(), RUN_ID, false, &required()));
        assert!(message.contains(conclusion), "{conclusion}: {message}");
        let requests = fake.requests();
        assert!(
            requests.iter().all(|path| !path.contains("/jobs")),
            "{conclusion}: {requests:?}"
        );
    }
}

#[test]
fn a_jobs_total_that_is_too_low_never_hides_the_later_pages() {
    let first: Vec<(String, &str)> = (0..99).map(|n| (format!("job-{n}"), "success")).collect();
    let mut entries: Vec<(&str, &str)> = first.iter().map(|(n, c)| (n.as_str(), *c)).collect();
    entries.push(("Required", "success"));
    let mut fake = concluded("failure", &[]);
    fake.respond(
        run_jobs_path(&repo(), RUN_ID, 1),
        &crate::support::required_jobs_total(&entries, 100),
    );
    fake.respond(
        run_jobs_path(&repo(), RUN_ID, 2),
        &crate::support::required_jobs_total(&[("Required", "failure")], 100),
    );
    let message = error_text(collect(&fake, &repo(), RUN_ID, false, &required()));
    assert!(message.contains("Required"), "{message}");
}

#[test]
fn the_required_check_it_is_given_decides_which_runs_are_measured() {
    let fake = concluded("failure", &[("Gate", "success"), ("Required", "failure")]);
    let gate = RequiredCheck::named(Some("Gate"));
    let metrics =
        collect(&fake, &repo(), RUN_ID, false, &gate).unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(metrics.run_id, RUN_ID);
    let message = error_text(collect(&fake, &repo(), RUN_ID, false, &required()));
    assert!(message.contains("Required"), "{message}");
}
