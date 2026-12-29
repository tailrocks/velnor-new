// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::host_controller::loop_driver::polling::requested_acquire_tests::curl;

use super::TestResult;
use super::fixture::{Case, REQUEST_ID, resume_with_context, seed_one};
use super::rows::{
    assert_neighbor, assert_no_evidence, assert_unknown_only, authorization, flip_column,
    mark_storage_initialization, reservation_row, reservation_state,
};

async fn stay_requested(case: &Case, fence: Option<i64>) -> TestResult<()> {
    let seeded = case.seeded(REQUEST_ID)?;
    let before = reservation_row(case.world.journal(), seeded.reservation).await?;
    let mut prepared = case.prepared(true)?;
    resume_with_context(
        case.world.scope(),
        case.world.journal(),
        &mut prepared,
        true,
    )
    .await?;
    assert_eq!(curl::posts()?, Vec::<String>::new());
    let row = authorization(&case.world, REQUEST_ID).await?;
    assert_eq!(row.state, "requested");
    assert!(row.json.is_none() && row.digest.is_none());
    assert_eq!(row.fence, fence);
    assert_eq!(
        reservation_row(case.world.journal(), seeded.reservation).await?,
        before
    );
    assert_eq!(reservation_state(case, seeded).await?, "reserved");
    assert_neighbor(&case.world).await
}

#[tokio::test(flavor = "multi_thread")]
async fn requested_fence_one_stays_requested_without_a_post() -> TestResult<()> {
    if curl::in_child() {
        return Box::pin(fence_one()).await;
    }
    curl::rerun(
        concat!(
            module_path!(),
            "::requested_fence_one_stays_requested_without_a_post"
        ),
        "grant",
    )
}

async fn fence_one() -> TestResult<()> {
    let case = seed_one(false, Some(1)).await?;
    assert_no_evidence(case.world.scope()).await?;
    stay_requested(&case, Some(1)).await
}

#[tokio::test(flavor = "multi_thread")]
async fn requested_fence_zero_storage_initialization_does_not_post_or_release() -> TestResult<()> {
    if curl::in_child() {
        return Box::pin(storage_initialization()).await;
    }
    curl::rerun(
        concat!(
            module_path!(),
            "::requested_fence_zero_storage_initialization_does_not_post_or_release"
        ),
        "grant",
    )
}

async fn storage_initialization() -> TestResult<()> {
    let case = seed_one(false, Some(0)).await?;
    let seeded = case.seeded(REQUEST_ID)?;
    mark_storage_initialization(&case.world, seeded).await?;
    assert_unknown_only(case.world.scope()).await?;
    stay_requested(&case, Some(0)).await
}

#[tokio::test(flavor = "multi_thread")]
async fn requested_fence_source_digest_mismatch_does_not_post() -> TestResult<()> {
    if curl::in_child() {
        return Box::pin(source_digest()).await;
    }
    curl::rerun(
        concat!(
            module_path!(),
            "::requested_fence_source_digest_mismatch_does_not_post"
        ),
        "grant",
    )
}

async fn source_digest() -> TestResult<()> {
    let case = seed_one(false, Some(0)).await?;
    flip_column(&case.world, "source_digest", REQUEST_ID).await?;
    assert_unknown_only(case.world.scope()).await?;
    stay_requested(&case, Some(0)).await
}

#[tokio::test(flavor = "multi_thread")]
async fn requested_fence_binding_digest_mismatch_does_not_post() -> TestResult<()> {
    if curl::in_child() {
        return Box::pin(binding_digest()).await;
    }
    curl::rerun(
        concat!(
            module_path!(),
            "::requested_fence_binding_digest_mismatch_does_not_post"
        ),
        "grant",
    )
}

async fn binding_digest() -> TestResult<()> {
    let case = seed_one(false, Some(0)).await?;
    flip_column(&case.world, "binding_digest", REQUEST_ID).await?;
    assert_unknown_only(case.world.scope()).await?;
    stay_requested(&case, Some(0)).await
}

#[tokio::test(flavor = "multi_thread")]
async fn requested_fence_policy_mode_mismatch_does_not_post() -> TestResult<()> {
    if curl::in_child() {
        return Box::pin(policy_mode()).await;
    }
    curl::rerun(
        concat!(
            module_path!(),
            "::requested_fence_policy_mode_mismatch_does_not_post"
        ),
        "grant",
    )
}

async fn policy_mode() -> TestResult<()> {
    let case = seed_one(false, Some(0)).await?;
    let changed = case
        .world
        .journal()
        .connection()
        .await?
        .execute(
            "UPDATE connection_request_authorizations SET policy_mode = CASE policy_mode WHEN 'repository' THEN 'branch_restricted' ELSE 'repository' END WHERE request_id = ?1",
            (REQUEST_ID,),
        )
        .await?;
    assert_eq!(changed, 1);
    assert_unknown_only(case.world.scope()).await?;
    stay_requested(&case, Some(0)).await
}

#[tokio::test(flavor = "multi_thread")]
async fn requested_fence_authority_model_mismatch_does_not_post() -> TestResult<()> {
    if curl::in_child() {
        return Box::pin(authority_model()).await;
    }
    curl::rerun(
        concat!(
            module_path!(),
            "::requested_fence_authority_model_mismatch_does_not_post"
        ),
        "grant",
    )
}

async fn authority_model() -> TestResult<()> {
    let case = seed_one(false, Some(0)).await?;
    let connection = case.world.journal().connection().await?;
    connection
        .execute("PRAGMA ignore_check_constraints = ON", ())
        .await?;
    let changed = connection
        .execute(
            "UPDATE connection_request_authorizations SET authority_model = 'foreign' WHERE request_id = ?1",
            (REQUEST_ID,),
        )
        .await?;
    connection
        .execute("PRAGMA ignore_check_constraints = OFF", ())
        .await?;
    assert_eq!(changed, 1);
    assert_unknown_only(case.world.scope()).await?;
    stay_requested(&case, Some(0)).await
}
