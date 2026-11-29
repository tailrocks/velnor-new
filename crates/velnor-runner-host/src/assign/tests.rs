// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::active_offer_job;
use velnor_runner_github::{InnerJob, InnerKind, ParsedBatch, SourceMetadata};

fn job(kind: InnerKind, request_id: i64) -> InnerJob {
    InnerJob {
        kind,
        request_id: Some(request_id),
        runner_id: None,
        runner_name: None,
        result: None,
        job_id: Some("job".to_owned()),
        labels: Vec::new(),
        fields: Vec::new(),
        source: SourceMetadata::default(),
    }
}

fn batch(jobs: Vec<InnerJob>) -> ParsedBatch {
    ParsedBatch {
        message_id: 1,
        raw_body: String::new(),
        statistics: None,
        jobs,
    }
}

fn kind_of(batch: &ParsedBatch, request_id: i64) -> Option<InnerKind> {
    active_offer_job(batch, request_id).map(|job| job.kind.clone())
}

#[test]
fn an_available_only_batch_gives_the_available_job() {
    let batch = batch(vec![job(InnerKind::Available, 7)]);
    assert_eq!(kind_of(&batch, 7), Some(InnerKind::Available));
}

#[test]
fn an_assigned_only_batch_gives_the_assigned_job() {
    let batch = batch(vec![job(InnerKind::Assigned, 7)]);
    assert_eq!(kind_of(&batch, 7), Some(InnerKind::Assigned));
}

#[test]
fn an_assigned_job_supersedes_an_available_one_with_the_same_identity() {
    let batch = batch(vec![
        job(InnerKind::Available, 7),
        job(InnerKind::Assigned, 7),
    ]);
    assert_eq!(kind_of(&batch, 7), Some(InnerKind::Assigned));
}

#[test]
fn a_completed_job_with_the_same_request_id_gives_none() {
    let batch = batch(vec![
        job(InnerKind::Assigned, 7),
        job(InnerKind::Completed, 7),
    ]);
    assert_eq!(kind_of(&batch, 7), None);
}

#[test]
fn an_unknown_request_id_gives_none() {
    let batch = batch(vec![job(InnerKind::Assigned, 7)]);
    assert_eq!(kind_of(&batch, 8), None);
}
