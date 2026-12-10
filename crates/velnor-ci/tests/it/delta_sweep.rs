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
fn pull(state: &str, base: u64, head: Option<u64>) -> (u16, String) {
    let head = head.map_or(Value::Null, |id| json!({"id": id}));
    (
        200,
        json!({"state":state, "base":{"repo":{"id":base}}, "head":{"repo":head}}).to_string(),
    )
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
    for id in 1..=20 {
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
        routes(vec![page(4, &closed_and_open())]),
        &[
            (42, pull("closed", 1, Some(1))),
            (43, pull("open", 1, Some(1))),
        ],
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
fn a_trim_deltas_sweep_leaves_foreign_pull_requests_refs_and_keys_alone_while_trimming_its_own() {
    let mut entries = closed_and_open();
    entries.extend([
        on_pull(5, 44, "rust-test"),
        on_pull(6, 45, "rust-test"),
        entry(7, 46, "rust-test", "refs/heads/main"),
        entry(8, 47, "rust-test", "refs/pull/48/merge"),
        foreign_entry(9, 49),
    ]);
    let routes = with_pulls(
        routes(vec![page(9, &entries)]),
        &[
            (42, pull("closed", 1, Some(1))),
            (43, pull("open", 1, Some(1))),
            (44, pull("closed", 99, Some(1))),
            (45, pull("closed", 1, None)),
        ],
    );
    let (output, deleted) = run(routes, &["--sweep"]);
    assert!(output.status.success(), "{}", text(&output));
    assert_eq!(deleted, [1, 2, 3]);
}

#[test]
fn a_trim_deltas_sweep_that_cannot_read_a_pull_request_deletes_nothing() {
    let mut entries = closed_and_open();
    entries.truncate(2);
    let healthy = with_pulls(
        routes(vec![page(2, &entries)]),
        &[(42, pull("closed", 1, Some(1)))],
    );
    let (output, deleted) = run(healthy, &["--sweep"]);
    assert!(output.status.success(), "{}", text(&output));
    assert_eq!(deleted, [1, 2]);
    entries.push(on_pull(3, 43, "rust-test"));
    let broken = with_pulls(
        routes(vec![page(3, &entries)]),
        &[(42, pull("closed", 1, Some(1))), (43, (500, String::new()))],
    );
    let (output, deleted) = run(broken, &["--sweep"]);
    assert!(!output.status.success(), "{}", text(&output));
    assert!(deleted.is_empty(), "{deleted:?}");
}

#[test]
fn a_trim_deltas_sweep_with_a_bad_second_listing_page_deletes_nothing() {
    let first = vec![on_pull(1, 42, "rust-test")];
    let second = vec![on_pull(2, 42, "rust-lint")];
    let pulls = [(42, pull("closed", 1, Some(1)))];
    let good = with_pulls(routes(vec![page(2, &first), page(2, &second)]), &pulls);
    let (output, deleted) = run(good, &["--sweep"]);
    assert!(output.status.success(), "{}", text(&output));
    assert_eq!(deleted, [1, 2]);
    for second_page in [(500, String::new()), page(3, &second)] {
        let bad = with_pulls(routes(vec![page(2, &first), second_page]), &pulls);
        let (output, deleted) = run(bad, &["--sweep"]);
        assert!(!output.status.success(), "{}", text(&output));
        assert!(deleted.is_empty(), "{deleted:?}");
    }
}

#[test]
fn a_trim_deltas_pr_deletes_one_closed_pull_requests_deltas_and_skips_a_fork_pull_request() {
    let pulls = [
        (42, pull("closed", 1, Some(1))),
        (44, pull("closed", 99, Some(1))),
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
        &[(43, pull("open", 1, Some(1)))],
    );
    let (output, deleted) = run(open, &["--pr", "43"]);
    assert!(output.status.success(), "{}", text(&output));
    assert_eq!(deleted, [3]);
    let closed = with_pulls(
        routes_listing("velnor-dlt-pr43-", vec![page(3, &entries)]),
        &[(43, pull("closed", 1, Some(1)))],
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
        &[(42, pull("closed", 1, Some(1)))],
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
