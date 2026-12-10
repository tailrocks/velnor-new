// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use serde_json::{Value, json};

use crate::facts::TestResult;
use crate::golden::update_requested;
use crate::release_token_pin::{Rendered, layout, secret_job_ids, steps, without_steps, workflow_parts};
use crate::token_shapes::{Region, Reviewed, Role, Shape, Shapes};
use crate::token_shapes_real::every_rendering;

#[derive(Default)]
pub(crate) struct Observed {
    pub(crate) steps: Vec<(Value, Region)>,
    pub(crate) jobs: Vec<(Value, bool)>,
    pub(crate) workflows: Vec<(Value, bool)>,
}

fn remember<T: PartialEq>(list: &mut Vec<T>, item: T) {
    if !list.contains(&item) {
        list.push(item);
    }
}

fn note(list: &mut Vec<(Value, bool)>, value: Value, mints: bool) {
    match list.iter_mut().find(|(seen, _)| *seen == value) {
        Some(entry) => entry.1 |= mints,
        None => list.push((value, mints)),
    }
}

pub(crate) fn observe(shapes: &Shapes, renderings: &[(String, Rendered)]) -> Result<Observed, String> {
    let mut seen = Observed::default();
    for (label, rendered) in renderings {
        for id in secret_job_ids(shapes, &rendered.workflow) {
            let job = &rendered.workflow["jobs"][&id];
            let regions = layout(shapes, &id, steps(job)).map_err(|error| format!("{label}: {error}"))?;
            for (step, region) in steps(job).iter().zip(regions) {
                remember(&mut seen.steps, (step.clone(), region));
            }
            let mints = steps(job).iter().any(|step| shapes.is_mint(step));
            note(&mut seen.jobs, without_steps(job), mints);
            note(&mut seen.workflows, workflow_parts(&rendered.workflow), mints);
        }
    }
    Ok(seen)
}

fn shape_value(shape: &Shape, regions: &[Region]) -> Value {
    let mut value = json!({"regions": regions.iter().map(|region| region.name()).collect::<Vec<_>>(), "step": shape.step});
    if let Some(label) = &shape.label {
        value["label"] = json!(label);
    }
    if let Some(role) = shape.role {
        value["role"] = json!(match role {
            Role::Mint => "mint",
            Role::Revoke => "revoke",
        });
    }
    if let Some(token) = &shape.token {
        value["token"] = json!(token);
    }
    if !shape.requires_before.is_empty() {
        value["requires_before"] = json!(shape.requires_before);
    }
    value
}

fn kept(known: &[Reviewed], observed: &[(Value, bool)]) -> Vec<Value> {
    let flag = |shape: &Value| observed.iter().find(|(seen, _)| seen == shape).map(|(_, mints)| *mints);
    let wrap = |shape: &Value, mints: bool| json!({"mints": mints, "shape": shape});
    let mut list: Vec<Value> = known
        .iter()
        .filter_map(|reviewed| flag(&reviewed.shape).map(|mints| wrap(&reviewed.shape, mints)))
        .collect();
    for (shape, mints) in observed {
        if !known.iter().any(|reviewed| reviewed.shape == *shape) {
            list.push(wrap(shape, *mints));
        }
    }
    list
}

fn pretty(list: &[Value]) -> String {
    format!("{}\n", serde_json::to_string_pretty(list).unwrap_or_default())
}

pub(crate) fn recorded(shapes: &Shapes, seen: &Observed) -> [String; 3] {
    let regions_of = |step: &Value| -> Vec<Region> {
        let mut regions: Vec<Region> = seen
            .steps
            .iter()
            .filter(|(other, _)| other == step)
            .map(|(_, region)| *region)
            .collect();
        regions.sort();
        regions
    };
    let mut known: Vec<Value> = shapes
        .steps
        .iter()
        .filter(|shape| !regions_of(&shape.step).is_empty())
        .map(|shape| shape_value(shape, &regions_of(&shape.step)))
        .collect();
    for (step, _) in &seen.steps {
        if !shapes.steps.iter().any(|shape| shape.step == *step) {
            let fresh = Shape {
                label: None,
                role: None,
                token: None,
                regions: BTreeSet::default(),
                requires_before: Vec::new(),
                step: step.clone(),
            };
            remember(&mut known, shape_value(&fresh, &regions_of(step)));
        }
    }
    [pretty(&known), pretty(&kept(&shapes.jobs, &seen.jobs)), pretty(&kept(&shapes.workflows, &seen.workflows))]
}

#[test]
fn the_reviewed_shape_files_are_exactly_what_every_rendering_records() -> TestResult {
    let shapes = Shapes::reviewed()?;
    let files = recorded(shapes, &observe(shapes, &every_rendering()?)?);
    let committed = [
        include_str!("../token_shapes/steps.json"),
        include_str!("../token_shapes/jobs.json"),
        include_str!("../token_shapes/workflows.json"),
    ];
    let names = ["steps.json", "jobs.json", "workflows.json"];
    if update_requested(std::env::var_os("UPDATE_GOLDENS").as_deref()) {
        for (name, text) in names.iter().zip(&files) {
            fs::write(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/token_shapes").join(name), text)?;
        }
        return Ok(());
    }
    for ((name, text), recorded) in names.iter().zip(committed).zip(&files) {
        assert!(
            text == recorded,
            "{name} holds a shape or region that no rendering produces, or lacks one it produces; run `UPDATE_GOLDENS=1 cargo nextest run -p velnor-gen -E 'test(the_reviewed_shape_files_are_exactly)'` and review the diff"
        );
    }
    Ok(())
}
