// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::error::Error;

use serde_json::{Value, json};
use velnor_gen::expected_traced;
use velnor_model::{PRIVATE_HANDOFF_HELPER, RELEASE_WORKFLOW_PATH, WORKFLOW_PATH};
use velnor_render::IMAGE_WORKFLOW_PATH;

use crate::facts::{TestResult, lock_pinned_tools};
use crate::golden::{load, sample_dirs, samples};
use crate::private_sources_handoff::{ASSET, HANDOFF_SECTION, ci_view, image_assets_view, release_config_view};
use crate::release_fixture::APP_MINT_FLOOR;
use crate::release_token_order::handoff_holds_the_key_and_token_only_in_the_private_sources_job;
use crate::release_yml_family_tag_push::tag_push_view;
use crate::step_refs_sweep::gate_patch;
use crate::release_token_pin::{
    Rendered, is_token_job_of, layout, mints, rendered_of, rendered_view, steps,
    token_job_is_pinned, token_jobs_are_pinned,
};
use crate::release_yml_private::rendered_release_at;
use crate::token_shapes::{JOBS_FILE, STEPS_FILE, Shapes};

pub(crate) fn handoff() -> Result<Rendered, Box<dyn Error>> {
    let mut view = ci_view(&["Cargo.toml", "tools/Cargo.toml"], &format!("{HANDOFF_SECTION}{ASSET}"))?;
    lock_pinned_tools(&mut view)?;
    rendered_view(&view, &WORKFLOW_PATH)
}

pub(crate) fn release() -> Result<Rendered, Box<dyn Error>> {
    rendered_release_at(APP_MINT_FLOOR, true)
}

pub(crate) fn every_rendering() -> Result<Vec<(String, Rendered)>, Box<dyn Error>> {
    let mut all = Vec::new();
    for sample in sample_dirs(&samples())? {
        let generated = expected_traced(&load(&sample)?)?;
        for path in generated.files.keys().filter(|path| path.as_str().starts_with(".github/workflows/")) {
            all.push((format!("{} {path:?}", sample.display()), rendered_of(&generated, path)?));
        }
    }
    all.push((String::from("handoff ci"), handoff()?));
    all.push((String::from("handoff image"), rendered_view(&image_assets_view()?, &IMAGE_WORKFLOW_PATH)?));
    all.push((String::from("release"), release()?));
    all.push((String::from("release without private sources"), rendered_release_at(APP_MINT_FLOOR, false)?));
    all.extend(helper_pinned()?);
    Ok(all)
}

fn token_jobs(rendered: &Rendered) -> Vec<String> {
    rendered.workflow["jobs"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(id, _)| id.clone())
        .filter(|id| is_token_job_of(&rendered.workflow, id))
        .collect()
}

#[test]
fn every_rendering_pins_its_token_jobs_to_reviewed_shapes() -> TestResult {
    let mut checked = 0;
    for (label, rendered) in every_rendering()? {
        checked += token_jobs_are_pinned(&rendered).map_err(|error| format!("{label}: {error}"))?;
    }
    assert!(checked >= 50, "{checked}");
    Ok(())
}

#[test]
fn the_token_jobs_found_by_behaviour_include_the_release_family_and_image_jobs() -> TestResult {
    let release = release()?;
    for job in ["release-pr", "tag", "build-app-linux-x64"] {
        assert!(token_jobs(&release).iter().any(|id| id == job), "{job}");
    }
    assert!(token_jobs(&handoff()?).iter().any(|id| id == "private-sources"));
    let image = rendered_view(&image_assets_view()?, &IMAGE_WORKFLOW_PATH)?;
    assert!(token_jobs(&image).iter().any(|id| id == "private-sources"));
    Ok(())
}

#[test]
fn the_handoff_holds_the_key_and_token_only_in_the_private_sources_job() -> TestResult {
    handoff_holds_the_key_and_token_only_in_the_private_sources_job(&handoff()?)
}

#[test]
fn no_reviewed_shape_or_region_is_unused() -> TestResult {
    let shapes = Shapes::reviewed()?;
    let mut steps_used = BTreeSet::new();
    let mut jobs_used = BTreeSet::new();
    let mut flows_used = BTreeSet::new();
    for (_, rendered) in every_rendering()? {
        for id in token_jobs(&rendered) {
            let job = &rendered.workflow["jobs"][&id];
            let layout = layout(&id, steps(job))?;
            for (at, step) in steps(job).iter().enumerate() {
                for (index, shape) in shapes.steps.iter().enumerate() {
                    if shape.step == *step {
                        steps_used.insert((index, layout.regions[at]));
                    }
                }
            }
            let mut scope = job.clone();
            scope.as_object_mut().map(|map| map.remove("steps"));
            jobs_used.extend(shapes.jobs.iter().position(|shape| *shape == scope));
            let parts: serde_json::Map<String, Value> = ["env", "defaults"]
                .into_iter()
                .filter_map(|key| rendered.workflow.get(key).map(|value| (key.to_owned(), value.clone())))
                .collect();
            flows_used.extend(shapes.workflows.iter().position(|shape| *shape == Value::Object(parts.clone())));
        }
    }
    for (index, shape) in shapes.steps.iter().enumerate() {
        for region in &shape.regions {
            assert!(steps_used.contains(&(index, *region)), "{STEPS_FILE}: {} is never rendered in the {} region", shape.step["name"], region.name());
        }
    }
    assert_eq!(jobs_used.len(), shapes.jobs.len(), "{JOBS_FILE} holds a shape that no rendering produces");
    assert_eq!(flows_used.len(), shapes.workflows.len(), "a workflow shape is never rendered");
    Ok(())
}

#[test]
fn a_renderer_change_to_a_token_job_fails_naming_the_step_and_the_field() -> TestResult {
    let release = release()?;
    let job = "release-pr";
    let at = steps(&release.workflow["jobs"][job]).iter().position(mints).ok_or("no mint")?;
    for (field, value) in [("run", json!("velnor-ci app-token --owner=attacker")), ("if", json!("${{ true }}")), ("shell", json!("bash"))] {
        let mut changed = release.clone();
        changed.workflow["jobs"][job]["steps"][at][field] = value;
        let error = token_job_is_pinned(&changed.workflow, job, &changed.workflow["jobs"][job])
            .expect_err("a changed mint step was accepted");
        for needle in ["Create the release App token", &format!("the field {field}"), "review the new step shape", STEPS_FILE] {
            assert!(error.contains(needle), "{needle}: {error}");
        }
    }
    Ok(())
}

fn helper_pinned() -> Result<Vec<(String, Rendered)>, Box<dyn Error>> {
    let (major, minor, patch) = PRIVATE_HANDOFF_HELPER;
    let pins = [
        APP_MINT_FLOOR.to_owned(),
        format!("0.1.{}", gate_patch("release_app_slug")?),
        format!("{major}.{minor}.{patch}"),
    ];
    let mut all = Vec::new();
    for pin in pins {
        all.push((format!("release at {pin}"), rendered_release_at(&pin, true)?));
        all.push((format!("tag push at {pin}"), rendered_view(&tag_push_view(&pin, true)?, &RELEASE_WORKFLOW_PATH)?));
    }
    let config = format!("{HANDOFF_SECTION}{ASSET}");
    all.push((String::from("release with assets"), rendered_view(&release_config_view(&config)?, &RELEASE_WORKFLOW_PATH)?));
    Ok(all)
}
