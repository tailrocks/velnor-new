// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use serde_json::Value;

use super::job_authority_inventory::{CI, enabled_at, generated, inventory, job_keys};
use crate::facts::TestResult;

const HELPER: &str = "0.1.135";
const GRANT: &str = "mbx-grant";
const OMITTED_NEEDS: [&str; 2] = ["rust-trim", GRANT];
const CLUSTER: &str = "runner = 'velnor-mac'\nhosted = false\npr_ci = 'label'\ncleanup_runner = 'ubuntu-26.04'\n\n[cache]\nmbx_remote = \"cluster\"\n\n[ci]\nroute_by_job_authority = true\n";

fn unlisted_needs(inventory: &Value, workflow: &str) -> BTreeSet<String> {
    let listed: BTreeSet<&str> = job_keys(inventory, workflow).into_iter().collect();
    inventory["workflows"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|entry| entry["path"] == workflow)
        .flat_map(|entry| entry["jobs"].as_array().into_iter().flatten())
        .flat_map(|job| job["needs"].as_array().into_iter().flatten())
        .filter_map(Value::as_str)
        .filter(|need| !listed.contains(need))
        .map(str::to_owned)
        .collect()
}

#[test]
fn the_inventory_omits_the_grant_job_and_the_compiling_jobs_wait_for_it() -> TestResult {
    let (files, notes) = generated(&enabled_at(HELPER, CLUSTER, None, &[CI])?)?;
    let inventory = inventory(&files)?;
    let listed = job_keys(&inventory, CI);
    assert!(!listed.contains(&GRANT), "{listed:?}");
    assert!(listed.contains(&"rust"), "{listed:?}");
    assert!(
        notes
            .iter()
            .any(|note| note.contains(&format!("job {GRANT} is left out"))),
        "{notes:?}"
    );
    let waiting: Vec<&Value> = inventory["workflows"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|entry| entry["path"] == CI)
        .flat_map(|entry| entry["jobs"].as_array().into_iter().flatten())
        .filter(|job| {
            job["needs"]
                .as_array()
                .is_some_and(|needs| needs.iter().any(|need| need == GRANT))
        })
        .collect();
    assert_ne!(waiting.len(), 0);
    assert_eq!(
        unlisted_needs(&inventory, CI),
        BTreeSet::from([GRANT.to_owned(), "rust-trim".to_owned()])
    );
    Ok(())
}

#[test]
fn every_inventory_edge_to_an_omitted_job_is_one_reviewed_target() -> TestResult {
    let live =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.velnor/job-authority-inventory.json");
    let inventory: Value = serde_json::from_str(&fs::read_to_string(live)?)?;
    let found = unlisted_needs(&inventory, CI);
    let allowed: BTreeSet<String> = OMITTED_NEEDS.map(str::to_owned).into();
    assert!(
        found.is_subset(&allowed),
        "a new edge to an omitted job: {found:?}"
    );
    Ok(())
}
