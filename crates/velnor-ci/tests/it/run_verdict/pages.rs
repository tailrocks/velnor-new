use super::*;
use crate::support::required_jobs_from;

const PAGE: usize = 100;

fn filled(index: usize, extra: &[(&str, &str)], total: usize) -> String {
    sized(index, PAGE, extra, total)
}

fn sized(index: usize, count: usize, extra: &[(&str, &str)], total: usize) -> String {
    let names: Vec<String> = (0..count - extra.len())
        .map(|n| format!("p{index}-{n}"))
        .collect();
    let mut entries: Vec<(&str, &str)> = names.iter().map(|n| (n.as_str(), "success")).collect();
    entries.extend_from_slice(extra);
    required_jobs_from(index * PAGE + 1, &entries, total)
}

fn tail(index: usize, entries: &[(&str, &str)], total: usize) -> String {
    required_jobs_from(index * PAGE + 1, entries, total)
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
    required_job_passed(fake, &repo(), RUN, &required())
}

fn full_pages(count: usize, total: usize) -> Vec<String> {
    (0..count).map(|n| filled(n, &[], total)).collect()
}

#[test]
fn every_page_of_jobs_is_read_before_the_verdict() {
    let later = pages(&[
        filled(0, &[], 101),
        tail(1, &[("Required", "success")], 101),
    ]);
    assert!(passed(&later));
    assert_eq!(later.verdict_lookups(), 2);
    let failed_later = pages(&[
        filled(0, &[("Required", "success")], 101),
        tail(1, &[("Required", "failure")], 101),
    ]);
    assert!(!passed(&failed_later));
}

#[test]
fn a_full_page_is_always_followed_by_the_next_page() {
    let fake = pages(&[
        filled(0, &[("Required", "success")], 100),
        tail(1, &[], 100),
    ]);
    assert!(passed(&fake));
    assert_eq!(fake.verdict_lookups(), 2);
}

#[test]
fn a_total_count_that_is_too_low_never_hides_the_later_pages() {
    let fake = pages(&[
        filled(0, &[("Required", "success")], 100),
        tail(1, &[("Required", "failure")], 100),
    ]);
    assert!(!passed(&fake));
}

#[test]
fn a_full_fifth_page_requires_the_sixth_page_to_be_empty() {
    let mut bodies = full_pages(5, 500);
    bodies[0] = filled(0, &[("Required", "success")], 500);
    let mut complete = bodies.clone();
    complete.push(tail(5, &[], 500));
    assert!(passed(&pages(&complete)));
    bodies.push(tail(5, &[("Required", "failure")], 500));
    assert!(!passed(&pages(&bodies)));
}

#[test]
fn exactly_six_hundred_jobs_require_an_empty_terminal_page() {
    let mut bodies = full_pages(6, 600);
    bodies[0] = filled(0, &[("Required", "success")], 600);
    let mut complete = bodies.clone();
    complete.push(tail(6, &[], 600));
    let fake = pages(&complete);
    assert!(passed(&fake));
    assert_eq!(fake.verdict_lookups(), 7);
    bodies.push(tail(6, &[("Required", "failure")], 600));
    assert!(!passed(&pages(&bodies)));
}

#[test]
fn the_sixth_page_is_read_when_it_is_short() {
    let mut bodies = full_pages(5, 501);
    bodies[0] = filled(0, &[("Required", "success")], 501);
    bodies.push(tail(5, &[("Cache", "success")], 501));
    let fake = pages(&bodies);
    assert!(passed(&fake));
    assert_eq!(fake.verdict_lookups(), 6);
}

#[test]
fn a_total_above_six_hundred_fails_closed_without_a_second_request() {
    let mut bodies = full_pages(2, 601);
    bodies[0] = filled(0, &[("Required", "success")], 601);
    let fake = pages(&bodies);
    assert!(!passed(&fake));
    assert_eq!(fake.verdict_lookups(), 1);
}

#[test]
fn a_shrinking_total_fails_closed() {
    let fake = pages(&[
        filled(0, &[("Required", "success")], 200),
        tail(1, &[("Cache", "success")], 101),
    ]);
    assert!(!passed(&fake));
}

#[test]
fn a_growing_total_fails_closed() {
    let fake = pages(&[
        filled(0, &[("Required", "success")], 150),
        sized(1, 51, &[("Cache", "success")], 151),
    ]);
    assert!(!passed(&fake));
}

#[test]
fn a_lying_total_on_a_short_page_fails_closed() {
    for total in [0, 1] {
        let fake = pages(&[
            tail(0, &[("Required", "success"), ("Cache", "success")], total),
            tail(1, &[("Required", "failure")], total),
        ]);
        assert!(!passed(&fake), "total {total}");
    }
}

#[test]
fn duplicate_job_ids_fail_closed() {
    let names: Vec<String> = (0..50).map(|n| format!("p0-{n}")).collect();
    let entries: Vec<(&str, &str)> = names.iter().map(|n| (n.as_str(), "success")).collect();
    let fake = pages(&[
        filled(0, &[("Required", "success")], 150),
        required_jobs_from(1, &entries, 150),
    ]);
    assert!(!passed(&fake));
}

#[test]
fn an_empty_middle_page_that_is_later_refilled_fails_closed() {
    let fake = pages(&[
        filled(0, &[], 150),
        tail(1, &[], 150),
        sized(2, 50, &[("Required", "success")], 150),
    ]);
    assert!(!passed(&fake));
}

#[test]
fn a_short_page_before_the_total_is_followed_by_the_next_page() {
    let later_success = pages(&[
        tail(0, &[("Cache", "success")], 2),
        tail(1, &[("Required", "success")], 2),
    ]);
    assert!(passed(&later_success));
    let later_failure = pages(&[
        tail(0, &[("Required", "success")], 2),
        tail(1, &[("Required", "failure")], 2),
    ]);
    assert!(!passed(&later_failure));
}
