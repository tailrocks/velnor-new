// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::json;

use crate::io::TestResult;
use crate::job_trust_boundary_equality::{golden_verdict, load, publish_entries};
use crate::job_trust_boundary_exceptions::guard;

#[test]
fn a_changed_producer_job_refuses_the_publish_exception() -> TestResult {
    let entry = publish_entries().find(|entry| entry.job == "image-cluster-svc-publish").ok_or("entry")?;
    let (workflow, dir) = load(entry)?;
    let cases = [
        ("/jobs/image-cluster-svc-build/outputs/sums-cluster-svc", "${{ steps.other.outputs.sums }}"),
        ("/jobs/image-cluster-svc-build/outputs/live", "true"),
        ("/jobs/image-gate/outputs/ready", "true"),
        ("/jobs/image-gate/runs-on", "self-hosted"),
    ];
    for (pointer, value) in cases {
        let mut changed = workflow.clone();
        *changed.pointer_mut(pointer).ok_or(pointer)? = json!(value);
        assert!(!guard(&changed, entry, &dir), "{pointer}");
        assert!(golden_verdict(entry, &changed, &dir).is_err(), "{pointer}");
    }
    let mut unrelated = workflow;
    unrelated["jobs"]["image-cluster-svc-advance"]["runs-on"] = json!("self-hosted");
    assert!(guard(&unrelated, entry, &dir), "a job the publish job does not need is not part of its shape");
    Ok(())
}
