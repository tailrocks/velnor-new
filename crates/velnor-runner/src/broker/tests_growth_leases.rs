// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::mirror::{Lease, Limits};
use super::tests_growth::{EAGER, TINY, Upstream, fetch, plant, present};
use super::{Broker, FailedStep, Request, Response, Window};

#[tokio::test]
async fn a_repair_runs_the_maintenance() {
    let upstream = Upstream::new("repair");
    let tip = upstream.commit_blob("feature", 1024);
    let (mirror, _) = fetch(&upstream, "feature", &tip, Limits::default()).await;
    let planted = plant(&mirror);
    let broker =
        Broker::new(upstream.facts("feature", &tip), upstream.store()).with_mirror_limits(EAGER);
    let reply = broker
        .handle(
            &mut None,
            Request::RepairMirror {
                token: None,
                window: Window::COMMIT,
                failed: FailedStep::Other,
                all_refs: false,
            },
        )
        .await;
    assert!(matches!(
        reply.response,
        Response::Sound | Response::Done { .. }
    ));
    assert!(!present(&mirror, &planted), "the repair skipped the gc");
}

fn is_kept_over_quota(notices: &[String]) -> bool {
    notices.iter().any(|notice| notice.contains("byte quota"))
}

#[tokio::test]
async fn a_mirror_still_over_quota_after_a_fresh_fetch_is_kept() {
    let upstream = Upstream::new("fresh");
    let tip = upstream.commit_blob("feature", 1024);
    fetch(&upstream, "feature", &tip, TINY).await;
    let (_, notices) = fetch(&upstream, "feature", &tip, TINY).await;
    assert!(is_kept_over_quota(&notices), "wiped again: {notices:?}");
}

#[tokio::test]
async fn growth_after_a_fresh_fetch_is_evicted_again() {
    let upstream = Upstream::new("grown");
    let first = upstream.commit_blob("feature", 1024);
    fetch(&upstream, "feature", &first, TINY).await;
    let second = upstream.commit_blob("other", 4 * 1024 * 1024);
    let (mirror, notices) = fetch(&upstream, "other", &second, TINY).await;
    assert!(present(&mirror, &second));
    assert!(
        !is_kept_over_quota(&notices),
        "grown mirror kept: {notices:?}"
    );
    assert!(!present(&mirror, &first), "the old contents survived");
}

#[tokio::test]
async fn a_running_jobs_objects_survive_garbage_collection() {
    let upstream = Upstream::new("gclease");
    let tip = upstream.commit_blob("feature", 1024);
    let (mirror, _) = fetch(&upstream, "feature", &tip, Limits::default()).await;
    let planted = plant(&mirror);
    let lease = Lease::shared(&mirror).await.expect("lease");
    fetch(&upstream, "feature", &tip, EAGER).await;
    assert!(present(&mirror, &planted), "gc pruned under a running job");
    drop(lease);
    fetch(&upstream, "feature", &tip, EAGER).await;
    assert!(!present(&mirror, &planted), "gc never pruned afterwards");
}

#[tokio::test]
async fn a_mirror_bound_to_a_job_survives_the_jobs_own_quota_fetch_and_its_lease_ends_with_the_broker()
 {
    let upstream = Upstream::new("bound");
    let tip = upstream.commit_blob("feature", 1024);
    let (mirror, _) = fetch(&upstream, "feature", &tip, Limits::default()).await;
    let planted = plant(&mirror);
    let facts = upstream.facts("feature", &tip);
    let broker = Broker::new(facts, upstream.store()).with_mirror_limits(TINY);
    assert_eq!(
        broker.read_only_dirs().expect("bind").first(),
        Some(&mirror)
    );
    let reply = broker
        .handle(
            &mut None,
            Request::FetchMirror {
                token: None,
                all_refs: false,
            },
        )
        .await;
    assert!(
        matches!(reply.response, Response::Done { .. }),
        "{:?}",
        reply.response
    );
    assert!(present(&mirror, &planted), "evicted under its own job");
    drop(broker);
    let (mirror, _) = fetch(&upstream, "feature", &tip, TINY).await;
    assert!(!present(&mirror, &planted), "never evicted after the job");
}
