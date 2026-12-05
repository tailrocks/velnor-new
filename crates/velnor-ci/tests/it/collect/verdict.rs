use super::*;
use crate::support::required_jobs;
use velnor_ci::github::run_jobs_path;

fn concluded(conclusion: &str, required: &[(&str, &str)]) -> FakeGitHub {
    let run = RUN.replace(
        "\"conclusion\": \"success\"",
        &format!("\"conclusion\": \"{conclusion}\""),
    );
    assert_ne!(run, RUN);
    let mut fake = FakeGitHub::recorded();
    fake.respond(run_path(&repo(), RUN_ID), &run);
    fake.respond(run_jobs_path(&repo(), RUN_ID, 1), &required_jobs(required));
    fake
}

#[test]
fn a_failed_run_whose_required_job_passed_is_measured() {
    let fake = concluded("failure", &[("Cache", "failure"), ("Required", "success")]);
    let metrics = collect(&fake, &repo(), RUN_ID, false).unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(metrics.run_id, RUN_ID);
    assert_eq!(metrics.jobs.len(), 3);
}

#[test]
fn a_failed_run_whose_required_job_failed_is_refused() {
    let fake = concluded("failure", &[("Required", "failure")]);
    let message = error_text(collect(&fake, &repo(), RUN_ID, false));
    assert!(
        message.contains("failure") && message.contains("Required"),
        "{message}"
    );
}

#[test]
fn a_cancelled_run_is_refused_even_when_its_required_job_passed() {
    let fake = concluded("cancelled", &[("Required", "success")]);
    let message = error_text(collect(&fake, &repo(), RUN_ID, false));
    assert!(
        message.contains("cancelled") && message.contains("Required"),
        "{message}"
    );
}
