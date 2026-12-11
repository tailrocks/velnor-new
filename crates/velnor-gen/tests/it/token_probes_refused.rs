// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use serde_json::{Value, json};
use velnor_model::WORKFLOW_PATH;
use velnor_render::IMAGE_WORKFLOW_PATH;

use crate::facts::TestResult;
use crate::private_sources_handoff::image_assets_view;
use crate::release_token_pin::{Rendered, rendered_view, token_jobs_are_pinned};
use crate::token_probes::{apply, probes};
use crate::token_shapes_real::{handoff, release};

const ACCEPTED_AT_40ACB4C: &str = include_str!("../token_shapes/accepted_at_40acb4c.json");

fn only(rendered: &Rendered, job: &str) -> Value {
    let mut workflow = rendered.workflow.clone();
    let kept = workflow["jobs"][job].clone();
    workflow["jobs"] = json!({ job: kept });
    workflow
}

fn bases() -> Result<Vec<(String, Value)>, Box<dyn Error>> {
    let release = release()?;
    let handoff = handoff()?;
    let image = rendered_view(&image_assets_view()?, &IMAGE_WORKFLOW_PATH)?;
    let _ = WORKFLOW_PATH;
    Ok(vec![
        (String::from("tag"), only(&release, "tag")),
        (String::from("release-pr"), only(&release, "release-pr")),
        (String::from("build-app-linux-x64"), only(&release, "build-app-linux-x64")),
        (String::from("private-sources"), only(&handoff, "private-sources")),
        (String::from("image private-sources"), only(&image, "private-sources")),
    ])
}

fn verdict(workflow: &Value) -> Result<usize, String> {
    token_jobs_are_pinned(&Rendered { workflow: workflow.clone() })
}

#[test]
fn every_probe_is_refused_on_every_token_job_it_applies_to() -> TestResult {
    let bases = bases()?;
    for (job, base) in &bases {
        assert_eq!(verdict(base), Ok(1), "{job}");
    }
    let rows = probes();
    assert!(rows.len() >= 300, "{}", rows.len());
    for row in &rows {
        let mut applied = 0;
        for (job, base) in &bases {
            let mut changed = base.clone();
            let id = base["jobs"].as_object().and_then(|jobs| jobs.keys().next().cloned()).ok_or("no job")?;
            if apply(&row.edit, &mut changed, &id) {
                applied += 1;
                let outcome = verdict(&changed);
                assert!(outcome.is_err(), "{job}: the probe `{}` was accepted", row.label);
            }
        }
        assert!(applied >= 1, "the probe `{}` applies to no base", row.label);
    }
    Ok(())
}

#[test]
fn the_probes_that_the_previous_round_accepted_are_rows_of_the_table() {
    let labels: Vec<String> = probes().into_iter().map(|row| row.label).collect();
    let accepted: Vec<String> = serde_json::from_str(ACCEPTED_AT_40ACB4C).unwrap_or_default();
    assert!(accepted.len() >= 100, "{}", accepted.len());
    for label in accepted {
        assert!(labels.contains(&label), "{label}");
    }
}
