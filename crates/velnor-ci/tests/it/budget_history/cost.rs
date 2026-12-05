use super::*;

fn own_listing(fake: &mut FakeGitHub, page: u32, runs: &[Value]) {
    fake.respond(
        event_runs_path(&repo(), &workflow_file(), "pull_request", None, page),
        &json!({ "total_count": 1000, "workflow_runs": runs }).to_string(),
    );
}

fn quiet_populations(fake: &mut FakeGitHub) {
    listing(fake, "push", Some("main"), 1, &[]);
    listing(fake, "schedule", None, 1, &[]);
}

fn run_of(id: u64, conclusion: &str, attempt: u32) -> Value {
    json!({
        "id": id, "event": "pull_request", "run_attempt": attempt, "head_branch": "feature",
        "status": "completed", "conclusion": conclusion
    })
}

fn pull_request_ids(fake: &FakeGitHub, last: usize) -> Vec<u64> {
    gather(fake, &repo(), "main", last, None)
        .unwrap_or_else(|e| unreachable!("{e}"))
        .iter()
        .filter(|history| history.population == Population::PullRequest)
        .flat_map(|history| history.samples.iter().map(|sample| sample.run_id))
        .collect()
}

fn passing(fake: &mut FakeGitHub, ids: std::ops::Range<u64>) -> Vec<Value> {
    ids.map(|id| {
        fake.required_success(&repo(), id);
        recorded_run(fake, id, 100);
        run_of(id, "success", 1)
    })
    .collect()
}

#[test]
fn the_history_stops_inspecting_runs_once_it_has_enough() {
    let mut fake = FakeGitHub::default();
    quiet_populations(&mut fake);
    let runs = passing(&mut fake, 1000..1100);
    own_listing(&mut fake, 1, &runs);
    assert_eq!(pull_request_ids(&fake, 3), [1000, 1001, 1002]);
    assert_eq!(fake.verdict_lookups(), 3);
}

#[test]
fn at_most_twenty_runs_of_a_page_are_inspected() {
    let mut fake = FakeGitHub::default();
    quiet_populations(&mut fake);
    let first = passing(&mut fake, 1000..1100);
    let second = passing(&mut fake, 2000..2100);
    own_listing(&mut fake, 1, &first);
    own_listing(&mut fake, 2, &second);
    let expected: Vec<u64> = (1000..1020).chain(2000..2010).collect();
    assert_eq!(pull_request_ids(&fake, 30), expected);
    assert_eq!(fake.verdict_lookups(), 30);
}

#[test]
fn the_lookup_cap_counts_lookups_on_pages_of_failing_runs() {
    let mut fake = FakeGitHub::default();
    quiet_populations(&mut fake);
    for (page, first) in [(1, 1000), (2, 2000)] {
        let runs: Vec<Value> = (first..first + 100)
            .map(|id| {
                fake.respond(
                    run_jobs_path(&repo(), id, 1),
                    &required_jobs(&[("Required", "failure")]),
                );
                run_of(id, "failure", 1)
            })
            .collect();
        own_listing(&mut fake, page, &runs);
    }
    own_listing(&mut fake, 3, &[]);
    assert_eq!(pull_request_ids(&fake, 5), Vec::<u64>::new());
    assert_eq!(fake.verdict_lookups(), 40);
    let third = event_runs_path(&repo(), &workflow_file(), "pull_request", None, 3);
    assert!(fake.requests().contains(&third));
}

#[test]
fn the_lookup_cap_counts_lookups_not_listing_entries() {
    let mut fake = FakeGitHub::default();
    quiet_populations(&mut fake);
    let mut runs = Vec::new();
    for id in 3000..3010 {
        fake.required_success(&repo(), id);
        runs.push(run_of(id, "cancelled", 1));
    }
    for id in 3010..3020 {
        fake.required_success(&repo(), id);
        runs.push(run_of(id, "timed_out", 1));
    }
    for id in 3020..3030 {
        fake.required_success(&repo(), id);
        runs.push(run_of(id, "success", 2));
    }
    runs.extend(passing(&mut fake, 4000..4070));
    own_listing(&mut fake, 1, &runs);
    own_listing(&mut fake, 2, &[]);
    let expected: Vec<u64> = (4000..4020).collect();
    assert_eq!(pull_request_ids(&fake, 100), expected);
    assert_eq!(fake.verdict_lookups(), 20);
}
