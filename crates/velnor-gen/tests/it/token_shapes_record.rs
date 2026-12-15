// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use serde_json::{Value, json};
use similar::TextDiff;

use crate::facts::TestResult;
use crate::release_token_pin::{
    Rendered, layout, mints, refuse_runtime_token_env, secret_job_ids, steps, without_steps, workflow_parts,
};
use crate::token_identity::{is_the_revoke_of, mints_a_token, names_revoke};
use crate::token_shapes::{Region, Reviewed, Role, Shape, Shapes};
use crate::token_shapes_real::every_rendering;

#[derive(Default)]
pub(crate) struct Observed {
    pub(crate) shapes: Shapes,
    pub(crate) steps: Vec<(Value, Region, String)>,
    pub(crate) jobs: Vec<(String, Value, bool)>,
    pub(crate) workflows: Vec<(Value, bool)>,
}

fn remember<T: PartialEq>(list: &mut Vec<T>, item: T) {
    if !list.contains(&item) {
        list.push(item);
    }
}

fn fresh_revokes(shapes: &mut Shapes, job: &Value) -> Result<(), String> {
    let tokens: Vec<&str> = steps(job)
        .iter()
        .filter(|step| mints_a_token(step))
        .filter_map(|step| step["id"].as_str())
        .collect();
    let mut granted = Vec::new();
    for step in steps(job).iter().filter(|step| shapes.matching(step).next().is_none()) {
        match tokens.iter().find(|token| is_the_revoke_of(step, token)) {
            Some(token) => granted.push(Shape {
                label: None,
                role: Some(Role::Revoke),
                token: Some((*token).to_owned()),
                regions: BTreeSet::from([Region::Window]),
                jobs: BTreeSet::new(),
                requires_before: Vec::new(),
                step: step.clone(),
            }),
            None if names_revoke(step) => {
                return Err(format!(
                    "the new step {} revokes a token but is not the reviewed revoke step of a token this job mints: review it and add it to steps.json by hand",
                    step["name"]
                ));
            }
            None => {}
        }
    }
    shapes.steps.extend(granted);
    Ok(())
}

fn scope_name(known: &[Reviewed], seen: &[(String, Value, bool)], id: &str, scope: &Value, mints: bool) -> String {
    let named = known
        .iter()
        .filter(|reviewed| reviewed.admits(scope, mints))
        .filter_map(|reviewed| reviewed.name.clone())
        .chain(seen.iter().filter(|(_, other, flag)| other == scope && *flag == mints).map(|(name, _, _)| name.clone()))
        .next();
    named.unwrap_or_else(|| {
        let taken = |name: &str| {
            known.iter().any(|reviewed| reviewed.name.as_deref() == Some(name)) || seen.iter().any(|(other, _, _)| other == name)
        };
        let mut name = id.to_owned();
        let mut count = 1;
        while taken(&name) {
            count += 1;
            name = format!("{id}-{count}");
        }
        name
    })
}

pub(crate) fn observe(shapes: &Shapes, renderings: &[(String, Rendered)]) -> Result<Observed, String> {
    let mut seen = Observed { shapes: shapes.clone(), ..Observed::default() };
    for (label, rendered) in renderings {
        for id in secret_job_ids(&rendered.workflow) {
            let job = &rendered.workflow["jobs"][&id];
            refuse_runtime_token_env(&id, &rendered.workflow, job).map_err(|error| format!("{label}: {error}"))?;
            fresh_revokes(&mut seen.shapes, job).map_err(|error| format!("{label}: {error}"))?;
            let regions = layout(&seen.shapes, &id, steps(job)).map_err(|error| format!("{label}: {error}"))?;
            let (scope, flag) = (without_steps(job), mints(job));
            let name = scope_name(&shapes.jobs, &seen.jobs, &id, &scope, flag);
            remember(&mut seen.jobs, (name.clone(), scope, flag));
            for (step, region) in steps(job).iter().zip(regions) {
                remember(&mut seen.steps, (step.clone(), region, name.clone()));
            }
            remember(&mut seen.workflows, (workflow_parts(&rendered.workflow), flag));
        }
    }
    Ok(seen)
}

fn shape_value(shape: &Shape, regions: &[Region], jobs: &[&str]) -> Value {
    let mut value = json!({"regions": regions.iter().map(|region| region.name()).collect::<Vec<_>>(), "jobs": jobs, "step": shape.step});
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

fn pretty(list: &[Value]) -> String {
    format!("{}\n", serde_json::to_string_pretty(list).unwrap_or_default())
}

fn ordered<T: Ord + Clone>(items: impl Iterator<Item = T>) -> Vec<T> {
    items.collect::<BTreeSet<T>>().into_iter().collect()
}

pub(crate) fn recorded(seen: &Observed) -> Result<[String; 3], String> {
    let mut steps_value = Vec::new();
    let mut listed: Vec<&Value> = Vec::new();
    for shape in &seen.shapes.steps {
        let regions = ordered(seen.steps.iter().filter(|(step, ..)| *step == shape.step).map(|(_, region, _)| *region));
        let jobs = ordered(seen.steps.iter().filter(|(step, ..)| *step == shape.step).map(|(_, _, name)| name.as_str()));
        if !regions.is_empty() && !listed.contains(&&shape.step) {
            listed.push(&shape.step);
            steps_value.push(shape_value(shape, &regions, &jobs));
        }
    }
    for (step, ..) in &seen.steps {
        if mints_a_token(step) && !listed.contains(&step) {
            return Err(format!(
                "the new step {} mints a token: review it, give it the role mint and its token, and add it to steps.json by hand",
                step["name"]
            ));
        }
        if !listed.contains(&step) {
            listed.push(step);
            let fresh = Shape {
                label: None,
                role: None,
                token: None,
                regions: BTreeSet::default(),
                jobs: BTreeSet::default(),
                requires_before: Vec::new(),
                step: step.clone(),
            };
            let regions = ordered(seen.steps.iter().filter(|(other, ..)| other == step).map(|(_, region, _)| *region));
            let jobs = ordered(seen.steps.iter().filter(|(other, ..)| other == step).map(|(_, _, name)| name.as_str()));
            steps_value.push(shape_value(&fresh, &regions, &jobs));
        }
    }
    let jobs: Vec<Value> = seen
        .jobs
        .iter()
        .map(|(name, shape, mints)| json!({"name": name, "mints": mints, "shape": shape}))
        .collect();
    let workflows: Vec<Value> = seen
        .workflows
        .iter()
        .map(|(shape, mints)| json!({"mints": mints, "shape": shape}))
        .collect();
    Ok([pretty(&steps_value), pretty(&jobs), pretty(&workflows)])
}

const SHAPE_FILES: [&str; 3] = ["steps.json", "jobs.json", "workflows.json"];

#[test]
fn the_reviewed_shape_files_are_exactly_what_every_rendering_records() -> TestResult {
    let shapes = Shapes::reviewed()?;
    let files = recorded(&observe(shapes, &every_rendering()?)?)?;
    let committed = [
        include_str!("../token_shapes/steps.json"),
        include_str!("../token_shapes/jobs.json"),
        include_str!("../token_shapes/workflows.json"),
    ];
    let mut drift = Vec::new();
    for ((name, text), recorded) in SHAPE_FILES.iter().zip(committed).zip(&files) {
        if text != recorded {
            let diff = TextDiff::from_lines(text, recorded.as_str())
                .unified_diff()
                .header(&format!("committed/{name}"), &format!("recorded/{name}"))
                .to_string();
            drift.push(format!(
                "{name} holds a shape or region that no rendering produces, or lacks one it produces\n{diff}"
            ));
        }
    }
    if !drift.is_empty() {
        return Err(format!(
            "run `mise run token-shapes`, review the diff and commit it:\n{}",
            drift.join("\n")
        )
        .into());
    }
    Ok(())
}

#[test]
#[ignore = "rewrites the reviewed token shape files; run with `mise run token-shapes`"]
fn write_the_token_shape_files() -> TestResult {
    let files = recorded(&observe(Shapes::reviewed()?, &every_rendering()?)?)?;
    for (name, text) in SHAPE_FILES.iter().zip(&files) {
        fs::write(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/token_shapes").join(name), text)?;
    }
    Ok(())
}
