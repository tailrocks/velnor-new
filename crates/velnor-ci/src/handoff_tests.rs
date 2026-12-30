// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::*;

fn job(text: &str) -> JobKey {
    JobKey::parse(text).unwrap_or_else(|e| unreachable!("{e}"))
}

#[test]
fn no_two_field_tuples_encode_alike() {
    let digest = [7_u8; 32];
    let first = signing_message(&job("ab"), 1, 12, &digest);
    let second = signing_message(&job("a"), 11, 2, &digest);
    let third = signing_message(&job("ab"), 11, 2, &digest);
    assert_ne!(first, second);
    assert_ne!(first, third);
    assert_ne!(second, third);
}

#[test]
fn a_short_job_is_priced_for_the_time_it_may_wait_for_a_runner() {
    assert_eq!(required_requests(&[5], 120), 271);
    assert_eq!(required_requests(&[5], 0), 165);
    assert_eq!(required_requests(&[360], 120), 271);
}

#[test]
fn a_copy_has_the_whole_wait_from_the_start_of_its_producer() {
    let minutes = |count: u64| Duration::from_secs(count * 60);
    assert_eq!(copy_wait_left(1_000, 1_000), minutes(15));
    assert_eq!(copy_wait_left(1_000, 1_000 + 4 * 60), minutes(11));
    assert_eq!(copy_wait_left(1_000, 1_000 + 16 * 60), Duration::ZERO);
    assert_eq!(copy_wait_left(1_000, 900), minutes(15));
}

#[test]
fn a_queued_producer_is_seen_soon_and_long_waits_leave_requests_for_others() {
    assert!(queued_poll_delay(0, 1.0) <= Duration::from_secs(10));
    let mut waited = Duration::ZERO;
    let looks = (0..1_000)
        .take_while(|look| {
            waited += queued_poll_delay(*look, 0.0);
            waited < Duration::from_hours(1)
        })
        .count();
    assert!(looks * 20 <= 700, "{looks}");
}

#[test]
fn a_long_deadline_cannot_price_a_run_out_of_the_hourly_budget() {
    assert_eq!(required_requests(&[360], 120), 2 * (83 + 1) + 101 + 2);
}

#[test]
fn the_poll_delay_doubles_from_five_to_a_sixty_second_ceiling() {
    let seconds: Vec<u64> = (0..6)
        .map(|round| poll_delay(round, 1.0).as_secs())
        .collect();
    assert_eq!(seconds, [5, 10, 20, 40, 60, 60]);
    assert!(poll_delay(9, 0.0) >= Duration::from_secs(45));
}

#[test]
fn a_copy_over_the_single_blob_limit_is_refused_with_its_size() {
    assert!(blob_refusal(5000 << 20).is_none());
    assert!(blob_refusal((5000 << 20) + 1).is_some_and(|text| text.contains("5242880001")));
}

#[test]
fn a_date_formats_as_the_service_expects() {
    assert_eq!(rfc3339_utc(1_700_000_000), "2023-11-14T22:13:20Z");
    assert_eq!(rfc3339_utc(951_782_400), "2000-02-29T00:00:00Z");
}

#[test]
fn only_git_db_and_declared_assets_are_entries() {
    let file = EntryKind::File { executable: false };
    let assets = ["tool.tar"];
    assert_eq!(
        classify(b"git/db/x-1/HEAD", file, &assets),
        Ok(Target::Cargo(
            ["git", "db", "x-1", "HEAD"].map(String::from).to_vec()
        ))
    );
    assert_eq!(
        classify(b"registry/index/idx/.cache/ab", file, &assets),
        Ok(Target::Cargo(
            ["registry", "index", "idx", ".cache", "ab"]
                .map(String::from)
                .to_vec()
        ))
    );
    assert_eq!(
        classify(b"assets/0/tool.tar", file, &assets),
        Ok(Target::Asset(0))
    );
    for bad in [
        &b"/git/db/x"[..],
        b"git/db/../x",
        b"git/db/./x",
        b"git/db//x",
        b"git/db",
        b"git/x",
        b"registry/other/x",
        b"registry/src",
        b"registry/src/idx/dep-1/lib.rs",
        b"assets/1/tool.tar",
        b"assets/0/other",
        b"etc/passwd",
    ] {
        assert!(classify(bad, file, &assets).is_err(), "{bad:?}");
    }
    assert!(classify(b"git/db/x", EntryKind::Other, &assets).is_err());
}

#[test]
fn the_consumer_budget_counts_each_poll_the_producer_checks_and_the_download() {
    let polls = 23;
    let checks = (0..polls).filter(|round| producer_due(*round)).count();
    assert_eq!(checks, 6);
    assert_eq!(consumer_requests(), 23 + 6 + 3 + 1 + 2 * 34);
}
