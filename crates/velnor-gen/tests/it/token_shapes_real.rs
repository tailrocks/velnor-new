// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use serde_json::{Value, json};
use velnor_gen::expected_traced;
use velnor_model::helper_gates::PRIVATE_HANDOFF_HELPER;
use velnor_model::{RELEASE_WORKFLOW_PATH, RepoView, WORKFLOW_PATH};
use velnor_render::IMAGE_WORKFLOW_PATH;

use crate::facts::{TestResult, lock_pinned_tools};
use crate::golden::{load, sample_dirs, samples};
use crate::private_sources_handoff::hold::{HOLD, pinned};
use crate::private_sources_handoff::{ASSET, HANDOFF_SECTION, ci_view, image_assets_view, release_repo};
use crate::release_fixture::{APP_MINT_FLOOR, RELEASE_HELPER_FLOOR};
use crate::release_token_order::handoff_holds_the_key_and_token_only_in_the_private_sources_job;
use crate::release_yml_family_tag_push::tag_push_view;
use crate::release_token_pin::{
    Rendered, rendered_of, rendered_view, secret_job_ids, steps, token_job_is_pinned,
    token_jobs_are_pinned,
};
use crate::release_yml_private::{rendered_release_at, rendered_release_at_unguarded};
use crate::step_refs_sweep::gate_patch;
use crate::token_identity::mints_a_token;
use crate::token_shapes::STEPS_FILE;

fn handoff_view() -> Result<RepoView, Box<dyn Error>> {
    let mut view = ci_view(&["Cargo.toml", "tools/Cargo.toml"], &format!("{HANDOFF_SECTION}{ASSET}"))?;
    lock_pinned_tools(&mut view)?;
    Ok(view)
}

pub(crate) fn handoff() -> Result<Rendered, Box<dyn Error>> {
    rendered_view(&handoff_view()?, &WORKFLOW_PATH)
}

pub(crate) fn release() -> Result<Rendered, Box<dyn Error>> {
    rendered_release_at(RELEASE_HELPER_FLOOR, true)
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
    all.push((String::from("handoff ci with a hold"), rendered_view(&pinned(handoff_view()?, HOLD)?, &WORKFLOW_PATH)?));
    all.push((String::from("handoff image with a hold"), rendered_view(&pinned(image_assets_view()?, HOLD)?, &IMAGE_WORKFLOW_PATH)?));
    all.push((String::from("release"), release()?));
    all.push((String::from("release without private sources"), rendered_release_at(RELEASE_HELPER_FLOOR, false)?));
    all.extend(helper_pinned()?);
    Ok(all)
}

fn token_jobs(rendered: &Rendered) -> Vec<String> {
    secret_job_ids(&rendered.workflow)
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
    for job in ["release-pr", "tag", "private-sources"] {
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
fn a_renderer_change_to_a_token_job_fails_naming_the_step_and_the_field() -> TestResult {
    let release = release()?;
    let job = "release-pr";
    let at = steps(&release.workflow["jobs"][job]).iter().position(mints_a_token).ok_or("no mint")?;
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

fn unguarded_rendered(
    view: &velnor_model::RepoView,
    path: &velnor_model::RepoPath,
) -> Result<Rendered, Box<dyn Error>> {
    let files = crate::release_unguarded::expected_release_nested_private(view)?;
    let text = files.get(path).ok_or("the workflow was not rendered")?;
    Ok(Rendered {
        workflow: crate::yaml_tree::document(text)?,
    })
}

fn helper_pinned() -> Result<Vec<(String, Rendered)>, Box<dyn Error>> {
    let (major, minor, patch) = PRIVATE_HANDOFF_HELPER.first();
    let pins = [
        APP_MINT_FLOOR.to_owned(),
        RELEASE_HELPER_FLOOR.to_owned(),
        format!("0.1.{}", gate_patch("release_app_slug")?),
        format!("{major}.{minor}.{patch}"),
    ];
    let mut all = Vec::new();
    for pin in pins {
        all.push((
            format!("release at {pin}"),
            rendered_release_at_unguarded(&pin, true)?,
        ));
        all.push((
            format!("tag push at {pin}"),
            unguarded_rendered(&tag_push_view(&pin, true)?, &RELEASE_WORKFLOW_PATH)?,
        ));
    }
    let config = format!("{HANDOFF_SECTION}{ASSET}");
    all.push((String::from("release with assets"), rendered_view(&release_repo(&config)?, &RELEASE_WORKFLOW_PATH)?));
    all.push((String::from("release with assets and a hold"), rendered_view(&pinned(release_repo(&config)?, HOLD)?, &RELEASE_WORKFLOW_PATH)?));
    Ok(all)
}

const REPOSITORY_CODE: [&str; 5] = ["Format", "Lint", "Documentation", "Check cluster-svc alone", "Test"];

#[test]
fn repository_code_moved_next_to_the_mint_is_refused_on_a_real_ci_job() -> TestResult {
    let mut moved = 0;
    for (label, rendered) in every_rendering()? {
        if !(label.contains("image-ghcr") && label.contains("ci.yml")) {
            continue;
        }
        let job = rendered.workflow["jobs"]["rust"].clone();
        assert_eq!(token_job_is_pinned(&rendered.workflow, "rust", &job), Ok(()));
        let list = steps(&job).to_vec();
        let mint = list.iter().position(mints_a_token).ok_or("no mint")?;
        for name in REPOSITORY_CODE {
            let from = list.iter().position(|step| step["name"] == name).ok_or(name)?;
            let mut changed = list.clone();
            let step = changed.remove(from);
            changed.insert(mint + 1, step);
            let mut workflow = rendered.workflow.clone();
            workflow["jobs"]["rust"]["steps"] = Value::Array(changed);
            let outcome = token_job_is_pinned(&workflow, "rust", &workflow["jobs"]["rust"]);
            let error = outcome.err().ok_or_else(|| format!("{name} right after the mint is accepted"))?;
            assert!(error.contains(name) && error.contains("not for the window region"), "{error}");
            moved += 1;
        }
    }
    assert_eq!(moved, REPOSITORY_CODE.len());
    Ok(())
}

#[test]
fn a_job_that_reads_an_unreviewed_secret_breaks_the_handoff_invariant() -> TestResult {
    let mut rendered = handoff()?;
    rendered.workflow["jobs"]["publish"] = json!({
        "runs-on": "ubuntu-26.04",
        "steps": [{"name": "Publish", "run": "echo hi", "env": {"K": "${{ secrets.OTHER_KEY }}"}}],
    });
    let error = handoff_holds_the_key_and_token_only_in_the_private_sources_job(&rendered)
        .err()
        .ok_or("a job outside build-* reads a secret and the invariant holds")?;
    assert!(error.to_string().starts_with("publish:"), "{error}");
    Ok(())
}
