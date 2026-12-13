use super::*;
use crate::support::required_jobs_total;

fn filled(prefix: &str, extra: &[(&str, &str)], total: usize) -> String {
    let names: Vec<String> = (0..100 - extra.len())
        .map(|n| format!("{prefix}-{n}"))
        .collect();
    let mut entries: Vec<(&str, &str)> = names.iter().map(|n| (n.as_str(), "success")).collect();
    entries.extend_from_slice(extra);
    required_jobs_total(&entries, total)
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
    (0..count)
        .map(|n| filled(&format!("p{n}"), &[], total))
        .collect()
}

#[test]
fn every_page_of_jobs_is_read_before_the_verdict() {
    let later = pages(&[
        filled("first", &[], 101),
        required_jobs_total(&[("Required", "success")], 101),
    ]);
    assert!(passed(&later));
    assert_eq!(later.verdict_lookups(), 2);
    let failed_later = pages(&[
        filled("first", &[("Required", "success")], 150),
        required_jobs_total(&[("Required", "failure")], 150),
    ]);
    assert!(!passed(&failed_later));
}

#[test]
fn a_full_page_is_always_followed_by_the_next_page() {
    let exact = pages(&[
        filled("only", &[("Required", "success")], 100),
        required_jobs_total(&[], 100),
    ]);
    assert!(passed(&exact));
    assert_eq!(exact.verdict_lookups(), 2);
}

fn lying_total(total: usize, first: &[(&str, &str)], second: &[(&str, &str)]) -> FakeGitHub {
    pages(&[
        filled("p", first, total),
        required_jobs_total(second, total),
    ])
}

#[test]
fn a_total_count_that_is_too_low_never_hides_the_later_pages() {
    for total in [100, 0, 1] {
        let hidden_failure = lying_total(
            total,
            &[("Required", "success")],
            &[("Required", "failure")],
        );
        assert!(!passed(&hidden_failure), "total {total}");
        assert_eq!(hidden_failure.verdict_lookups(), 2, "total {total}");
        let later_success = lying_total(total, &[], &[("Required", "success")]);
        assert!(passed(&later_success), "total {total}");
    }
}

#[test]
fn exactly_five_hundred_jobs_are_read_and_judged() {
    let mut bodies = full_pages(5, 500);
    bodies[0] = filled("p0", &[("Required", "success")], 500);
    bodies.push(required_jobs_total(&[("Required", "failure")], 500));
    let fake = pages(&bodies);
    assert!(passed(&fake));
    assert_eq!(fake.verdict_lookups(), 5);
    let mut failing = full_pages(5, 500);
    failing[0] = filled("p0", &[("Required", "success")], 500);
    failing[3] = filled("p3", &[("Required", "failure")], 500);
    assert!(!passed(&pages(&failing)));
}

#[test]
fn the_fifth_page_is_read_when_it_is_short() {
    let mut bodies = full_pages(4, 401);
    bodies.push(required_jobs_total(&[("Required", "success")], 401));
    assert!(passed(&pages(&bodies)));
    let mut early = full_pages(4, 499);
    early[0] = filled("p0", &[("Required", "success")], 499);
    early.push(required_jobs_total(&[("Cache", "success")], 499));
    assert!(passed(&pages(&early)));
}

#[test]
fn a_run_with_more_than_five_hundred_jobs_fails_closed() {
    let mut bodies = full_pages(5, 501);
    bodies[0] = filled("p0", &[("Required", "success")], 501);
    bodies.push(required_jobs_total(&[("Required", "success")], 501));
    let fake = pages(&bodies);
    assert!(!passed(&fake));
    assert_eq!(fake.verdict_lookups(), 5);
    let mut failing = full_pages(5, 501);
    failing[0] = filled("p0", &[("Required", "success")], 501);
    failing.push(required_jobs_total(&[("Required", "failure")], 501));
    assert!(!passed(&pages(&failing)));
}
