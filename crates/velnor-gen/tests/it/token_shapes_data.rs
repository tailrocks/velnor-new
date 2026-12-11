// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;

use serde_json::{Value, json};

use crate::token_identity::{exports_runtime, is_the_revoke_of, mints_a_token};
use crate::token_shapes::{Region, Role, Shapes};

const STEP_KEYS: [&str; 11] = [
    "name",
    "id",
    "if",
    "uses",
    "with",
    "run",
    "shell",
    "env",
    "working-directory",
    "continue-on-error",
    "timeout-minutes",
];

fn canonical(text: &str) -> bool {
    serde_json::from_str::<Value>(text)
        .and_then(|value| serde_json::to_string_pretty(&value))
        .is_ok_and(|pretty| format!("{pretty}\n") == text)
}

fn distinct(values: &[&Value]) -> bool {
    let texts: BTreeSet<String> = values.iter().map(ToString::to_string).collect();
    texts.len() == values.len()
}

#[test]
fn the_reviewed_shape_files_are_canonical_json() {
    for (file, text) in [
        ("steps.json", include_str!("../token_shapes/steps.json")),
        ("jobs.json", include_str!("../token_shapes/jobs.json")),
        ("workflows.json", include_str!("../token_shapes/workflows.json")),
    ] {
        assert!(canonical(text), "{file} is not the pretty-printed form of its own value");
    }
}

#[test]
fn every_step_shape_is_a_complete_value_of_known_fields_in_one_or_more_regions() {
    let shapes = Shapes::reviewed().expect("the reviewed shapes parse");
    assert!(shapes.steps.len() >= 100);
    for shape in &shapes.steps {
        let map = shape.step.as_object().expect("a step shape is an object");
        assert!(!shape.regions.is_empty(), "{}", shape.step);
        assert!(map.keys().all(|key| STEP_KEYS.contains(&key.as_str())), "{}", shape.step);
        assert!(map.contains_key("name") || map.contains_key("id"), "{}", shape.step);
        assert!(map.contains_key("run") != map.contains_key("uses"), "{}", shape.step);
    }
    assert!(distinct(&shapes.steps.iter().map(|shape| &shape.step).collect::<Vec<_>>()));
}

#[test]
fn a_mint_and_a_revoke_shape_live_in_a_window_and_pair_by_token() {
    let shapes = Shapes::reviewed().expect("the reviewed shapes parse");
    let tokens = |role: Role| -> BTreeSet<&str> {
        shapes
            .steps
            .iter()
            .filter(|shape| shape.role == Some(role))
            .filter_map(|shape| shape.token.as_deref())
            .collect()
    };
    for shape in shapes.steps.iter().filter(|shape| shape.role.is_some()) {
        assert_eq!(shape.regions, BTreeSet::from([Region::Window]), "{}", shape.step);
        if shape.role == Some(Role::Mint) {
            assert_eq!(shape.step["id"].as_str(), shape.token.as_deref(), "{}", shape.step);
        }
    }
    assert!(!tokens(Role::Mint).is_empty());
    assert_eq!(tokens(Role::Mint), tokens(Role::Revoke));
}

#[test]
fn a_required_guard_is_a_before_region_label_some_shape_carries() {
    let shapes = Shapes::reviewed().expect("the reviewed shapes parse");
    let required: BTreeSet<&str> = shapes
        .steps
        .iter()
        .flat_map(|shape| shape.requires_before.iter().map(String::as_str))
        .collect();
    assert!(!required.is_empty());
    for label in required {
        let carriers: Vec<_> = shapes.steps.iter().filter(|shape| shape.label.as_deref() == Some(label)).collect();
        assert!(!carriers.is_empty(), "{label}");
        for shape in carriers {
            assert_eq!(shape.regions, BTreeSet::from([Region::Before]), "{}", shape.step);
        }
    }
}

#[test]
fn a_job_shape_has_no_steps_no_container_no_services_and_no_inherited_secrets() {
    let shapes = Shapes::reviewed().expect("the reviewed shapes parse");
    assert!(shapes.jobs.len() >= 10);
    for reviewed in &shapes.jobs {
        let job = &reviewed.shape;
        let map = job.as_object().expect("a job shape is an object");
        for key in ["steps", "container", "services", "secrets", "uses"] {
            assert!(!map.contains_key(key), "{key}: {job}");
        }
    }
    for list in [&shapes.jobs, &shapes.workflows] {
        let keyed: Vec<Value> = list.iter().map(|reviewed| json!([reviewed.mints, reviewed.shape])).collect();
        assert!(distinct(&keyed.iter().collect::<Vec<_>>()));
    }
    let names: BTreeSet<_> = shapes.jobs.iter().filter_map(|reviewed| reviewed.name.as_deref()).collect();
    assert_eq!(names.len(), shapes.jobs.len());
}

#[test]
fn a_revoke_shape_is_the_whole_reviewed_revoke_step_and_a_mint_shape_is_a_mint_by_identity() {
    let shapes = Shapes::reviewed().expect("the reviewed shapes parse");
    for shape in &shapes.steps {
        match (shape.role, shape.token.as_deref()) {
            (Some(Role::Revoke), Some(token)) => {
                assert!(is_the_revoke_of(&shape.step, token), "{}", shape.step);
            }
            (Some(Role::Mint), _) => assert!(mints_a_token(&shape.step), "{}", shape.step),
            _ => assert!(!mints_a_token(&shape.step), "{}", shape.step),
        }
    }
}

#[test]
fn every_step_shape_names_only_job_shapes_that_exist_and_the_export_has_its_own_region() {
    let shapes = Shapes::reviewed().expect("the reviewed shapes parse");
    let names: BTreeSet<&str> = shapes.jobs.iter().filter_map(|reviewed| reviewed.name.as_deref()).collect();
    for shape in &shapes.steps {
        assert!(!shape.jobs.is_empty(), "{}", shape.step);
        assert!(shape.jobs.iter().all(|name| names.contains(name.as_str())), "{}", shape.step);
        if exports_runtime(&shape.step) {
            assert_eq!(shape.regions, BTreeSet::from([Region::Exported]), "{}", shape.step);
        }
    }
}
