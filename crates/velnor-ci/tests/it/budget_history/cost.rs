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

fn walk(fake: &FakeGitHub, last: usize) -> (Vec<u64>, Vec<Stopped>) {
    let gathered = gather(fake, &repo(), "main", last, None, &required())
        .unwrap_or_else(|e| unreachable!("{e}"));
    let ids = gathered
        .histories
        .iter()
        .filter(|history| history.population == Population::PullRequest)
        .flat_map(|history| history.samples.iter().map(|sample| sample.run_id))
        .collect();
    (ids, gathered.stopped)
}

fn passing(fake: &mut FakeGitHub, ids: std::ops::Range<u64>) -> Vec<Value> {
    ids.map(|id| {
        fake.required_success(&repo(), id);
        recorded_run(fake, id, 100);
        run_of(id, "success", 1)
    })
    .collect()
}

fn failing(fake: &mut FakeGitHub, ids: std::ops::Range<u64>) -> Vec<Value> {
    ids.map(|id| {
        fake.respond(
            run_jobs_path(&repo(), id, 1),
            &required_jobs(&[("Required", "failure")]),
        );
        run_of(id, "failure", 1)
    })
    .collect()
}

fn requested(fake: &FakeGitHub, page: u32) -> bool {
    let path = event_runs_path(&repo(), &workflow_file(), "pull_request", None, page);
    fake.requests().contains(&path)
}

#[test]
fn the_history_stops_inspecting_runs_once_it_has_enough() {
    let mut fake = FakeGitHub::default();
    quiet_populations(&mut fake);
    let runs = passing(&mut fake, 1000..1100);
    own_listing(&mut fake, 1, &runs);
    assert_eq!(walk(&fake, 3).0, [1000, 1001, 1002]);
    assert_eq!(fake.verdict_lookups(), 3);
}

#[test]
fn the_walk_measures_the_newest_passing_runs_and_never_skips_to_an_older_page() {
    let mut fake = FakeGitHub::default();
    quiet_populations(&mut fake);
    let mut first = failing(&mut fake, 981..1001);
    first.reverse();
    let mut newer = passing(&mut fake, 901..981);
    newer.reverse();
    first.extend(newer);
    let mut second = passing(&mut fake, 801..901);
    second.reverse();
    own_listing(&mut fake, 1, &first);
    own_listing(&mut fake, 2, &second);
    let expected: Vec<u64> = (971..981).rev().collect();
    let (ids, stopped) = walk(&fake, 10);
    assert_eq!(ids, expected);
    assert_eq!(stopped, Vec::<Stopped>::new());
    assert_eq!(fake.verdict_lookups(), 30);
    assert!(!requested(&fake, 2));
}

#[test]
fn a_walk_that_reaches_the_cap_stops_and_says_so() {
    let mut fake = FakeGitHub::default();
    quiet_populations(&mut fake);
    let page = failing(&mut fake, 1000..1100);
    own_listing(&mut fake, 1, &page);
    let older = passing(&mut fake, 2000..2100);
    own_listing(&mut fake, 2, &older);
    let (ids, stopped) = walk(&fake, 5);
    assert!(ids.is_empty(), "{ids:?}");
    assert_eq!(
        stopped,
        [Stopped {
            population: Population::PullRequest,
            passed: 0
        }]
    );
    assert_eq!(fake.verdict_lookups(), 100);
    assert!(requested(&fake, 2));
}

#[test]
fn a_walk_that_reaches_the_cap_still_judges_the_running_run_on_its_own() {
    let mut fake = FakeGitHub::default();
    let page = failing(&mut fake, 1000..1100);
    listing(&mut fake, "push", Some("main"), 1, &page);
    listing(
        &mut fake,
        "push",
        Some("main"),
        2,
        &[listed(9999, "push", "main")],
    );
    listing(&mut fake, "pull_request", None, 1, &[]);
    listing(&mut fake, "schedule", None, 1, &[]);
    let running = executing(&mut fake, REVERT, "push", 93);
    let gathered = gather(&fake, &repo(), "main", 10, Some(&running), &required())
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(
        gathered.stopped,
        [Stopped {
            population: Population::MainPush,
            passed: 0
        }]
    );
    let ids: Vec<u64> = gathered.histories[0]
        .samples
        .iter()
        .map(|s| s.run_id)
        .collect();
    assert_eq!(ids, [REVERT]);
}

#[test]
fn a_walk_that_reaches_the_cap_keeps_the_runs_it_found() {
    let mut fake = FakeGitHub::default();
    quiet_populations(&mut fake);
    let mut page = failing(&mut fake, 1000..1099);
    page.extend(passing(&mut fake, 5000..5001));
    own_listing(&mut fake, 1, &page);
    let older = passing(&mut fake, 2000..2100);
    own_listing(&mut fake, 2, &older);
    let (ids, stopped) = walk(&fake, 10);
    assert_eq!(ids, [5000]);
    assert_eq!(
        stopped,
        [Stopped {
            population: Population::PullRequest,
            passed: 1
        }]
    );
    assert_eq!(fake.verdict_lookups(), 100);
    assert!(requested(&fake, 2));
}

#[test]
fn the_cap_can_end_in_the_middle_of_a_page() {
    let mut fake = FakeGitHub::default();
    quiet_populations(&mut fake);
    let mut first = failing(&mut fake, 1000..1060);
    for id in 1060..1100 {
        fake.required_success(&repo(), id);
        first.push(run_of(id, "cancelled", 1));
    }
    own_listing(&mut fake, 1, &first);
    let second = failing(&mut fake, 2000..2100);
    own_listing(&mut fake, 2, &second);
    let third = passing(&mut fake, 3000..3100);
    own_listing(&mut fake, 3, &third);
    let (ids, stopped) = walk(&fake, 10);
    assert!(ids.is_empty(), "{ids:?}");
    assert_eq!(
        stopped,
        [Stopped {
            population: Population::PullRequest,
            passed: 0
        }]
    );
    assert_eq!(fake.verdict_lookups(), 100);
    assert!(requested(&fake, 2));
    assert!(!requested(&fake, 3));
}

#[test]
fn entries_that_need_no_lookup_do_not_use_the_cap() {
    let mut fake = FakeGitHub::default();
    quiet_populations(&mut fake);
    let mut first = Vec::new();
    for id in 3000..3100 {
        fake.required_success(&repo(), id);
        let run = match id % 3 {
            0 => run_of(id, "cancelled", 1),
            1 => run_of(id, "timed_out", 1),
            _ => run_of(id, "success", 2),
        };
        first.push(run);
    }
    own_listing(&mut fake, 1, &first);
    let second = passing(&mut fake, 4000..4070);
    own_listing(&mut fake, 2, &second);
    let expected: Vec<u64> = (4000..4070).collect();
    let (ids, stopped) = walk(&fake, 100);
    assert_eq!(ids, expected);
    assert_eq!(stopped, Vec::<Stopped>::new());
    assert_eq!(fake.verdict_lookups(), 70);
    assert!(requested(&fake, 2));
}

#[test]
fn passing_runs_after_a_few_failures_fill_the_window() {
    let mut fake = FakeGitHub::default();
    quiet_populations(&mut fake);
    let mut page = failing(&mut fake, 1000..1005);
    page.extend(passing(&mut fake, 2000..2095));
    own_listing(&mut fake, 1, &page);
    let expected: Vec<u64> = (2000..2010).collect();
    assert_eq!(walk(&fake, 10).0, expected);
    assert_eq!(fake.verdict_lookups(), 15);
}

#[test]
fn a_cap_used_up_by_the_last_checked_entry_leaves_no_note_when_nothing_follows() {
    let mut fake = FakeGitHub::default();
    quiet_populations(&mut fake);
    let page = failing(&mut fake, 1000..1100);
    own_listing(&mut fake, 1, &page);
    own_listing(&mut fake, 2, &[]);
    let (ids, stopped) = walk(&fake, 5);
    assert!(ids.is_empty(), "{ids:?}");
    assert_eq!(stopped, Vec::<Stopped>::new());
    assert_eq!(fake.verdict_lookups(), 100);
}
