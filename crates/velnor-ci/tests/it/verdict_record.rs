// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use velnor_ci::verdict::{Evidence, Refusal, RunEvidence, VerdictMatch, decide};

use crate::verdict_world::{PLAN, World, recorded};

const RUN_URL: &str = "https://github.com/tailrocks/velnor-new/actions/runs/100";

#[test]
fn record_writes_the_attempt_tree_and_plan_and_is_repeatable() {
    let world = World::new();
    let first = recorded(&world.checkout, PLAN);
    let again = recorded(&world.checkout, PLAN);
    assert_eq!(first, again);
    let parsed: serde_json::Value =
        serde_json::from_str(&first).unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(parsed["format"], 3);
    assert_eq!(parsed["attempt"], 1);
    assert_eq!(parsed["tree"], crate::verdict_world::tree(&world.checkout));
    assert_eq!(parsed["plan"]["rust_root_mode"], "some");
    assert_eq!(parsed["workflow_sha256"].as_str().map(str::len), Some(64));
    assert_eq!(
        parsed["helper_version"].as_str(),
        Some(env!("CARGO_PKG_VERSION"))
    );
    assert_eq!(parsed["config_digest"].as_str().map(str::len), Some(64));
    assert!(parsed.get("runner").is_none());
    let temp = world.checkout.root().join("runner-temp/velnor-verdict");
    let files: Vec<_> = std::fs::read_dir(&temp)
        .unwrap_or_else(|e| unreachable!("{e}"))
        .flatten()
        .map(|entry| entry.file_name())
        .collect();
    assert_eq!(files, ["verdict.json"]);
}

#[test]
fn a_run_whose_jobs_report_no_attempt_is_refused_even_for_a_verdict_of_attempt_zero() {
    let own = VerdictMatch {
        format: 3,
        attempt: 0,
        tree: "tree".to_owned(),
        plan: BTreeMap::new(),
        workflow_sha256: "workflow".to_owned(),
        helper_version: "0.1.132".to_owned(),
        config_digest: "config".to_owned(),
    };
    let evidence = Evidence {
        same_repository: true,
        head_tree: "tree".to_owned(),
        behind_by: 0,
        target: "main".to_owned(),
        forbids_force_push: true,
        run: Some(RunEvidence {
            url: RUN_URL.to_owned(),
            jobs: Vec::new(),
            verdict: Ok(own.clone()),
        }),
    };
    assert_eq!(decide(&evidence, &own, &[]), Err(Refusal::NoAttempt));
}
