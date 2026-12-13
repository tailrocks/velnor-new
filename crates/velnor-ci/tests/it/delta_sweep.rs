// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::process::Output;

type Routes = BTreeMap<String, (u16, String)>;

fn entry(id: u64, pull: u64, lane: &str, reference: &str) -> Value {
    json!({"id":id, "key":format!("velnor-dlt-pr{pull}-{lane}.root.Linux-X64-0123456789abcdef-11111111-123"), "ref":reference, "created_at":format!("2026-11-17T00:00:{id:02}Z")})
}
fn on_pull(id: u64, pull: u64, lane: &str) -> Value {
    entry(id, pull, lane, &format!("refs/pull/{pull}/merge"))
}
fn foreign_entry(id: u64, pull: u64) -> Value {
    json!({"id":id, "key":format!("velnor-other-pr{pull}-x"), "ref":format!("refs/pull/{pull}/merge"), "created_at":format!("2026-11-17T00:00:{id:02}Z")})
}
fn pull_json(number: u64, state: &str, base: u64, head: Option<u64>) -> Value {
    let head = head.map_or(Value::Null, |id| json!({"id": id}));
    json!({"number":number, "state":state, "base":{"repo":{"id":base}}, "head":{"repo":head}})
}
fn pull(number: u64, state: &str, base: u64, head: Option<u64>) -> (u16, String) {
    (200, pull_json(number, state, base, head).to_string())
}
fn page(total: usize, entries: &[Value]) -> (u16, String) {
    (
        200,
        json!({"total_count":total, "actions_caches":entries}).to_string(),
    )
}
fn routes(pages: Vec<(u16, String)>) -> Routes {
    routes_listing("velnor-dlt-pr", pages)
}
fn routes_listing(key: &str, pages: Vec<(u16, String)>) -> Routes {
    let mut routes = Routes::new();
    routes.insert(
        "/repos/owner/repo".to_owned(),
        (200, json!({"id":1}).to_string()),
    );
    for (index, reply) in pages.into_iter().enumerate() {
        routes.insert(
            format!(
                "/repos/owner/repo/actions/caches?key={key}&per_page=100&page={}",
                index + 1
            ),
            reply,
        );
    }
    for id in 1..=120 {
        routes.insert(
            format!("/repos/owner/repo/actions/caches/{id}"),
            (200, String::new()),
        );
    }
    routes
}
fn run(routes: Routes, args: &[&str]) -> (Output, Vec<u64>) {
    let (api, log) = crate::io::serve_recording(routes);
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_velnor-ci"))
        .args(["cache", "trim-deltas"])
        .args(args)
        .env("GITHUB_API_URL", api)
        .env("GITHUB_REPOSITORY", "owner/repo")
        .env("GITHUB_TOKEN", "recorded")
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    let mut deleted: Vec<u64> = log
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter()
        .filter_map(|path| {
            path.strip_prefix("/repos/owner/repo/actions/caches/")?
                .parse()
                .ok()
        })
        .collect();
    deleted.sort_unstable();
    (output, deleted)
}
fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}
fn with_pulls(mut routes: Routes, pulls: &[(u64, (u16, String))]) -> Routes {
    for (number, reply) in pulls {
        routes.insert(format!("/repos/owner/repo/pulls/{number}"), reply.clone());
    }
    routes
}
fn open_listing(page: usize) -> String {
    format!("/repos/owner/repo/pulls?state=open&per_page=100&page={page}")
}
fn with_open(mut routes: Routes, pages: &[Vec<Value>]) -> Routes {
    for (index, pulls) in pages.iter().enumerate() {
        routes.insert(open_listing(index + 1), (200, json!(pulls).to_string()));
    }
    routes
}
fn closed_pull(number: u64) -> (u64, (u16, String)) {
    (number, pull(number, "closed", 1, Some(1)))
}
fn open_pull(number: u64) -> (u64, (u16, String)) {
    (number, pull(number, "open", 1, Some(1)))
}
fn closed_and_open() -> Vec<Value> {
    vec![
        on_pull(1, 42, "rust-test"),
        on_pull(2, 42, "rust-lint"),
        on_pull(3, 43, "rust-test"),
        on_pull(4, 43, "rust-test"),
    ]
}

#[test]
fn a_scheduled_trim_deltas_sweep_deletes_a_closed_pull_requests_deltas_and_keeps_an_open_ones() {
    let routes = with_pulls(
        with_open(
            routes(vec![page(4, &closed_and_open())]),
            &[vec![pull_json(43, "open", 1, Some(1))]],
        ),
        &[closed_pull(42)],
    );
    let (output, deleted) = run(routes, &["--sweep"]);
    assert!(output.status.success(), "{}", text(&output));
    assert_eq!(deleted, [1, 2, 3]);
    assert!(
        text(&output).contains("swept 2 pull requests, deleted 3 delta entries"),
        "{}",
        text(&output)
    );
}

#[test]
fn a_trim_deltas_sweep_leaves_open_fork_pull_requests_foreign_refs_and_keys_alone() {
    let mut entries = closed_and_open();
    entries.extend([
        on_pull(5, 44, "rust-test"),
        on_pull(6, 45, "rust-test"),
        entry(7, 46, "rust-test", "refs/heads/main"),
        entry(8, 47, "rust-test", "refs/pull/48/merge"),
        foreign_entry(9, 49),
        on_pull(10, 50, "rust-test"),
    ]);
    let routes = with_pulls(
        with_open(
            routes(vec![page(10, &entries)]),
            &[vec![
                pull_json(43, "open", 1, Some(1)),
                pull_json(44, "open", 99, Some(1)),
                pull_json(45, "open", 1, None),
            ]],
        ),
        &[closed_pull(42), (50, pull(50, "closed", 1, Some(99)))],
    );
    let (output, deleted) = run(routes, &["--sweep"]);
    assert!(output.status.success(), "{}", text(&output));
    assert_eq!(deleted, [1, 2, 3, 10]);
}

#[test]
fn a_trim_deltas_sweep_that_loses_one_delete_stops_that_pull_request_reports_it_and_sweeps_the_rest()
 {
    let open = [vec![pull_json(43, "open", 1, Some(1))]];
    let pulls = [closed_pull(42)];
    let mut failing = with_pulls(
        with_open(routes(vec![page(4, &closed_and_open())]), &open),
        &pulls,
    );
    failing.insert(
        "/repos/owner/repo/actions/caches/1".to_owned(),
        (500, String::new()),
    );
    let (output, deleted) = run(failing, &["--sweep"]);
    assert!(!output.status.success(), "{}", text(&output));
    assert!(text(&output).contains("1 failed"), "{}", text(&output));
    assert_eq!(deleted, [1, 3]);
    let mut gone = with_pulls(
        with_open(routes(vec![page(4, &closed_and_open())]), &open),
        &pulls,
    );
    gone.remove("/repos/owner/repo/actions/caches/1");
    let (output, deleted) = run(gone, &["--sweep"]);
    assert!(output.status.success(), "{}", text(&output));
    assert_eq!(deleted, [1, 2, 3]);
}

#[test]
fn a_trim_deltas_sweep_confirms_a_pull_request_the_open_listing_omitted_before_deleting_it() {
    let routes = with_pulls(
        with_open(routes(vec![page(4, &closed_and_open())]), &[vec![]]),
        &[closed_pull(42), open_pull(43)],
    );
    let (output, deleted) = run(routes, &["--sweep"]);
    assert!(output.status.success(), "{}", text(&output));
    assert_eq!(deleted, [1, 2, 3]);
}

#[test]
fn a_trim_deltas_sweep_skips_a_pull_request_it_cannot_confirm_as_closed_and_reports_it() {
    let routes = with_pulls(
        with_open(routes(vec![page(4, &closed_and_open())]), &[vec![]]),
        &[(42, (500, String::new())), open_pull(43)],
    );
    let (output, deleted) = run(routes, &["--sweep"]);
    assert!(!output.status.success(), "{}", text(&output));
    assert!(text(&output).contains("1 failed"), "{}", text(&output));
    assert_eq!(deleted, [3]);
}

#[test]
fn a_trim_deltas_sweep_that_cannot_list_the_open_pull_requests_deletes_nothing() {
    let routes = with_pulls(
        routes(vec![page(4, &closed_and_open())]),
        &[closed_pull(42)],
    );
    let mut broken = routes.clone();
    broken.insert(open_listing(1), (500, String::new()));
    let (output, deleted) = run(broken, &["--sweep"]);
    assert!(!output.status.success(), "{}", text(&output));
    assert!(deleted.is_empty(), "{deleted:?}");
    let (output, deleted) = run(
        with_open(routes, &[vec![pull_json(43, "open", 1, Some(1))]]),
        &["--sweep"],
    );
    assert!(output.status.success(), "{}", text(&output));
    assert_eq!(deleted, [1, 2, 3]);
}

#[test]
fn a_trim_deltas_sweep_reads_every_page_of_open_pull_requests() {
    let filler = |from: u64| -> Vec<Value> {
        (from..from + 100)
            .map(|number| pull_json(number, "open", 1, Some(1)))
            .collect()
    };
    let entries = [on_pull(3, 43, "rust-test"), on_pull(4, 43, "rust-test")];
    let routes = with_open(
        routes(vec![page(2, &entries)]),
        &[filler(100), vec![pull_json(43, "open", 1, Some(1))]],
    );
    let (output, deleted) = run(routes, &["--sweep"]);
    assert!(output.status.success(), "{}", text(&output));
    assert_eq!(deleted, [3]);
}

#[test]
fn a_trim_deltas_sweep_survives_a_drifting_total_and_a_repeated_entry_between_pages() {
    let first: Vec<Value> = (1..=100).map(|id| on_pull(id, 42, "rust-test")).collect();
    let second = vec![on_pull(100, 42, "rust-test"), on_pull(101, 42, "rust-test")];
    let drifting = with_pulls(
        with_open(
            routes(vec![page(150, &first), page(160, &second)]),
            &[vec![]],
        ),
        &[closed_pull(42)],
    );
    let (output, deleted) = run(drifting, &["--sweep"]);
    assert!(output.status.success(), "{}", text(&output));
    assert_eq!(deleted, (1..=101).collect::<Vec<u64>>());
    let broken = with_open(
        routes(vec![page(150, &first), (500, String::new())]),
        &[vec![]],
    );
    let (output, deleted) = run(broken, &["--sweep"]);
    assert!(!output.status.success(), "{}", text(&output));
    assert!(deleted.is_empty(), "{deleted:?}");
}

#[test]
fn a_trim_deltas_pr_deletes_one_closed_pull_requests_deltas_and_leaves_an_open_fork_pull_request() {
    let pulls = [
        (42, pull(42, "closed", 1, Some(1))),
        (44, pull(44, "open", 99, Some(1))),
    ];
    let own = routes_listing(
        "velnor-dlt-pr42-",
        vec![page(
            2,
            &[on_pull(1, 42, "rust-test"), on_pull(2, 42, "rust-lint")],
        )],
    );
    let (output, deleted) = run(with_pulls(own, &pulls), &["--pr", "42"]);
    assert!(output.status.success(), "{}", text(&output));
    assert_eq!(deleted, [1, 2]);
    assert!(
        text(&output).contains("swept 1 pull requests, deleted 2 delta entries"),
        "{}",
        text(&output)
    );
    let fork = routes_listing(
        "velnor-dlt-pr44-",
        vec![page(1, &[on_pull(3, 44, "rust-test")])],
    );
    let (output, deleted) = run(with_pulls(fork, &pulls), &["--pr", "44"]);
    assert!(output.status.success(), "{}", text(&output));
    assert!(deleted.is_empty(), "{deleted:?}");
}

#[test]
fn a_trim_deltas_pr_keeps_the_newest_delta_per_lane_of_an_open_pull_request() {
    let entries = vec![
        on_pull(3, 43, "rust-test"),
        on_pull(4, 43, "rust-test"),
        on_pull(5, 43, "rust-lint"),
    ];
    let open = with_pulls(
        routes_listing("velnor-dlt-pr43-", vec![page(3, &entries)]),
        &[(43, pull(43, "open", 1, Some(1)))],
    );
    let (output, deleted) = run(open, &["--pr", "43"]);
    assert!(output.status.success(), "{}", text(&output));
    assert_eq!(deleted, [3]);
    let closed = with_pulls(
        routes_listing("velnor-dlt-pr43-", vec![page(3, &entries)]),
        &[(43, pull(43, "closed", 1, Some(1)))],
    );
    let (output, deleted) = run(closed, &["--pr", "43"]);
    assert!(output.status.success(), "{}", text(&output));
    assert_eq!(deleted, [3, 4, 5]);
}

#[test]
fn a_trim_deltas_pr_that_cannot_read_its_pull_request_deletes_nothing() {
    let entries = vec![on_pull(1, 42, "rust-test")];
    let healthy = with_pulls(
        routes_listing("velnor-dlt-pr42-", vec![page(1, &entries)]),
        &[(42, pull(42, "closed", 1, Some(1)))],
    );
    let (output, deleted) = run(healthy, &["--pr", "42"]);
    assert!(output.status.success(), "{}", text(&output));
    assert_eq!(deleted, [1]);
    let broken = with_pulls(
        routes_listing("velnor-dlt-pr42-", vec![page(1, &entries)]),
        &[(42, (500, String::new()))],
    );
    let (output, deleted) = run(broken, &["--pr", "42"]);
    assert!(!output.status.success(), "{}", text(&output));
    assert!(deleted.is_empty(), "{deleted:?}");
}

#[test]
fn trim_deltas_takes_exactly_one_of_a_run_id_a_sweep_or_a_pull_request() {
    use clap::Parser;
    let parses = |extra: &[&str]| {
        let mut args = vec!["velnor-ci", "cache", "trim-deltas"];
        args.extend(extra);
        velnor_ci::cli::Cli::try_parse_from(args).is_ok()
    };
    assert!(parses(&["--sweep"]));
    assert!(parses(&["--run-id", "1"]));
    assert!(parses(&["--pr", "1"]));
    assert!(!parses(&["--sweep", "--run-id", "1"]));
    assert!(!parses(&["--pr", "1", "--sweep"]));
    assert!(!parses(&["--pr", "1", "--run-id", "1"]));
    assert!(!parses(&[]));
}
