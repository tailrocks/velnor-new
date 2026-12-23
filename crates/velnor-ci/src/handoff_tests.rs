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
fn a_long_deadline_cannot_price_a_run_out_of_the_hourly_budget() {
    assert_eq!(required_requests(&[360]), 2 * (83 + 1) + 32);
}

#[test]
fn the_hold_is_priced_at_its_slowest_polls_for_at_most_one_hour() {
    assert_eq!(hold_requests(0), 0);
    assert_eq!(hold_requests(20), 2 * 5);
    assert_eq!(hold_requests(340), 2 * 13);
}

#[test]
fn the_hold_polls_faster_while_many_requests_remain_and_slower_when_few_do() {
    let seconds = |remaining| hold_delay(remaining, 0.0).as_secs();
    assert_eq!(seconds(Some(1000)), 15);
    assert_eq!(seconds(Some(700)), 60);
    assert_eq!(seconds(Some(400)), 60);
    assert_eq!(seconds(Some(399)), 300);
    assert_eq!(seconds(Some(0)), 300);
    assert_eq!(seconds(None), 60);
    assert_eq!(hold_delay(Some(1000), 1.0), Duration::from_secs(20));
}

#[test]
fn the_hold_ends_at_the_later_of_its_own_minutes_and_the_minute_of_the_job() {
    let minutes = Duration::from_mins;
    assert_eq!(
        hold_ends_in(15, 355, minutes(5), Some(minutes(7))),
        minutes(348)
    );
    assert_eq!(
        hold_ends_in(15, 355, minutes(5), Some(minutes(350))),
        minutes(10)
    );
    assert_eq!(hold_ends_in(15, 355, minutes(5), None), minutes(10));
    assert_eq!(
        hold_ends_in(15, 355, minutes(15), Some(minutes(355))),
        Duration::ZERO
    );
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
    assert_eq!(consumer_requests(), 23 + 6 + 3);
}
