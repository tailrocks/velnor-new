// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;

use serde_json::Value;

use crate::release_token_pin::mints;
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
fn a_mint_shape_is_exactly_a_step_that_mints_and_lives_in_a_window() {
    for shape in &Shapes::reviewed().expect("the reviewed shapes parse").steps {
        assert_eq!(mints(&shape.step), shape.role == Some(Role::Mint), "{}", shape.step);
        if shape.role.is_some() {
            assert_eq!(shape.regions, BTreeSet::from([Region::Window]), "{}", shape.step);
        }
    }
}

#[test]
fn a_required_guard_is_a_label_some_shape_carries() {
    let shapes = Shapes::reviewed().expect("the reviewed shapes parse");
    let labels: BTreeSet<&str> = shapes.steps.iter().filter_map(|shape| shape.label.as_deref()).collect();
    let required: BTreeSet<&str> = shapes
        .steps
        .iter()
        .flat_map(|shape| shape.requires_before.iter().map(String::as_str))
        .collect();
    assert!(!required.is_empty());
    for label in required {
        assert!(labels.contains(label), "{label}");
    }
    for shape in shapes.steps.iter().filter(|shape| shape.label.is_some()) {
        assert_eq!(shape.regions, BTreeSet::from([Region::Before]), "{}", shape.step);
    }
}

#[test]
fn a_job_shape_has_no_steps_no_container_no_services_and_no_inherited_secrets() {
    let shapes = Shapes::reviewed().expect("the reviewed shapes parse");
    assert!(shapes.jobs.len() >= 10);
    for job in &shapes.jobs {
        let map = job.as_object().expect("a job shape is an object");
        for key in ["steps", "container", "services", "secrets", "uses"] {
            assert!(!map.contains_key(key), "{key}: {job}");
        }
    }
    assert!(distinct(&shapes.jobs.iter().collect::<Vec<_>>()));
    assert!(distinct(&shapes.workflows.iter().collect::<Vec<_>>()));
}
