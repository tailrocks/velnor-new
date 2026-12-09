// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value;

use crate::job_trust_boundary_ordered_data_1::CLASSES_1;
use crate::job_trust_boundary_ordered_data_2::CLASSES_2;

#[derive(Clone, Copy)]
pub(crate) enum Scope {
    Any,
    Files(&'static [&'static str]),
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Shape {
    Run(&'static str),
    Uses(&'static str),
}

pub(crate) struct Class {
    pub(crate) scope: Scope,
    pub(crate) shape: Shape,
    pub(crate) reason: &'static str,
}

pub(crate) const fn run(scope: Scope, run: &'static str, reason: &'static str) -> Class {
    Class { scope, shape: Shape::Run(run), reason }
}

pub(crate) const fn uses(scope: Scope, name: &'static str, reason: &'static str) -> Class {
    Class { scope, shape: Shape::Uses(name), reason }
}

pub(crate) fn classes() -> impl Iterator<Item = &'static Class> {
    CLASSES_1.iter().chain(CLASSES_2)
}

fn base(workflow: &str) -> &str {
    workflow.rsplit('/').next().unwrap_or(workflow)
}

pub(crate) fn class_matches(class: &Class, workflow: &str, step: &Value) -> bool {
    let in_scope = match class.scope {
        Scope::Any => true,
        Scope::Files(files) => files.contains(&base(workflow)),
    };
    in_scope
        && match class.shape {
            Shape::Run(run) => step["uses"].is_null() && step["run"].as_str() == Some(run),
            Shape::Uses(name) => step["run"].is_null()
                && step["uses"].as_str().is_some_and(|uses| uses.split('@').next() == Some(name)),
        }
}

pub(crate) fn classified(workflow: &str, step: &Value) -> bool {
    classes().any(|class| class_matches(class, workflow, step))
}
