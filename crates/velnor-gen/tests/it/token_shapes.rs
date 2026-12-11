// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::sync::OnceLock;

use serde_json::Value;

use crate::token_identity::is_the_revoke_of;

pub(crate) const STEPS_FILE: &str = "crates/velnor-gen/tests/token_shapes/steps.json";
pub(crate) const JOBS_FILE: &str = "crates/velnor-gen/tests/token_shapes/jobs.json";
pub(crate) const WORKFLOWS_FILE: &str = "crates/velnor-gen/tests/token_shapes/workflows.json";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Region {
    Plain,
    Before,
    Window,
    Between,
    After,
    Exported,
}

impl Region {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Plain => "plain",
            Self::Before => "before",
            Self::Window => "window",
            Self::Between => "between",
            Self::After => "after",
            Self::Exported => "exported",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Role {
    Mint,
    Revoke,
}

#[derive(Clone, Debug)]
pub(crate) struct Shape {
    pub(crate) label: Option<String>,
    pub(crate) role: Option<Role>,
    pub(crate) token: Option<String>,
    pub(crate) regions: BTreeSet<Region>,
    pub(crate) jobs: BTreeSet<String>,
    pub(crate) requires_before: Vec<String>,
    pub(crate) step: Value,
}

#[derive(Clone, Debug)]
pub(crate) struct Reviewed {
    pub(crate) name: Option<String>,
    pub(crate) mints: bool,
    pub(crate) shape: Value,
}

impl Reviewed {
    fn parse(value: &Value, named: bool) -> Result<Self, String> {
        let map = value.as_object().ok_or("a reviewed value is not an object")?;
        if map.len() != 2 + usize::from(named) {
            return Err(String::from("a reviewed value holds keys other than name, mints and shape"));
        }
        let name = map.get("name").and_then(Value::as_str).map(str::to_owned);
        if name.is_some() != named {
            return Err(String::from("a reviewed value has a name where none belongs, or lacks one"));
        }
        Ok(Self {
            name,
            mints: map.get("mints").and_then(Value::as_bool).ok_or("a reviewed value has no mints flag")?,
            shape: map.get("shape").cloned().ok_or("a reviewed value has no shape")?,
        })
    }

    pub(crate) fn admits(&self, shape: &Value, mints: bool) -> bool {
        self.shape == *shape && self.mints == mints
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Shapes {
    pub(crate) steps: Vec<Shape>,
    pub(crate) jobs: Vec<Reviewed>,
    pub(crate) workflows: Vec<Reviewed>,
}

fn region_of(name: &str) -> Result<Region, String> {
    [Region::Plain, Region::Before, Region::Window, Region::Between, Region::After, Region::Exported]
        .into_iter()
        .find(|region| region.name() == name)
        .ok_or_else(|| format!("unknown region {name}"))
}

fn role_of(name: Option<&str>) -> Result<Option<Role>, String> {
    match name {
        None => Ok(None),
        Some("mint") => Ok(Some(Role::Mint)),
        Some("revoke") => Ok(Some(Role::Revoke)),
        Some(other) => Err(format!("unknown role {other}")),
    }
}

const SHAPE_KEYS: [&str; 7] = ["label", "role", "token", "regions", "jobs", "requires_before", "step"];

impl Shape {
    fn parse(value: &Value) -> Result<Self, String> {
        let map = value.as_object().ok_or("a step shape is not an object")?;
        if let Some(key) = map.keys().find(|key| !SHAPE_KEYS.contains(&key.as_str())) {
            return Err(format!("a step shape has the unknown key {key}"));
        }
        let strings = |key: &str| -> Result<Vec<&str>, String> {
            map.get(key)
                .and_then(Value::as_array)
                .ok_or_else(|| format!("a step shape has no {key} list"))?
                .iter()
                .map(|item| item.as_str().ok_or_else(|| format!("{key} holds a non-string")))
                .collect()
        };
        let regions = strings("regions")?
            .into_iter()
            .map(region_of)
            .collect::<Result<BTreeSet<_>, _>>()?;
        let jobs = strings("jobs")?.into_iter().map(str::to_owned).collect();
        let requires_before = map
            .get("requires_before")
            .map(|_| strings("requires_before"))
            .transpose()?
            .unwrap_or_default()
            .into_iter()
            .map(str::to_owned)
            .collect();
        let role = role_of(map.get("role").and_then(Value::as_str))?;
        let token = map.get("token").and_then(Value::as_str).map(str::to_owned);
        if role.is_some() != token.is_some() {
            return Err(String::from("a step shape has a role without a token, or a token without a role"));
        }
        Ok(Self {
            label: map.get("label").and_then(Value::as_str).map(str::to_owned),
            role,
            token,
            regions,
            jobs,
            requires_before,
            step: map.get("step").cloned().ok_or("a step shape has no step")?,
        })
    }
}

impl Shapes {
    pub(crate) fn parse(steps: &str, jobs: &str, workflows: &str) -> Result<Self, String> {
        let list = |text: &str, file: &str| -> Result<Vec<Value>, String> {
            match serde_json::from_str::<Value>(text).map_err(|error| format!("{file}: {error}"))? {
                Value::Array(items) => Ok(items),
                _ => Err(format!("{file} is not a list")),
            }
        };
        Ok(Self {
            steps: list(steps, STEPS_FILE)?
                .iter()
                .map(Shape::parse)
                .collect::<Result<_, _>>()?,
            jobs: list(jobs, JOBS_FILE)?
                .iter()
                .map(|value| Reviewed::parse(value, true))
                .collect::<Result<_, _>>()?,
            workflows: list(workflows, WORKFLOWS_FILE)?
                .iter()
                .map(|value| Reviewed::parse(value, false))
                .collect::<Result<_, _>>()?,
        })
    }

    pub(crate) fn reviewed() -> Result<&'static Self, String> {
        static REVIEWED: OnceLock<Result<Shapes, String>> = OnceLock::new();
        REVIEWED
            .get_or_init(|| {
                Self::parse(
                include_str!("../token_shapes/steps.json"),
                include_str!("../token_shapes/jobs.json"),
                include_str!("../token_shapes/workflows.json"),
                )
            })
            .as_ref()
            .map_err(|error| format!("the reviewed token shapes do not parse: {error}"))
    }

    pub(crate) fn matching(&self, step: &Value) -> impl Iterator<Item = &Shape> {
        self.steps.iter().filter(move |shape| shape.step == *step)
    }

    pub(crate) fn scopes(&self, scope: &Value, mints: bool) -> BTreeSet<&str> {
        self.jobs
            .iter()
            .filter(|reviewed| reviewed.admits(scope, mints))
            .filter_map(|reviewed| reviewed.name.as_deref())
            .collect()
    }

    pub(crate) fn is_mint(&self, step: &Value) -> bool {
        self.matching(step).any(|shape| shape.role == Some(Role::Mint))
    }

    pub(crate) fn mint_token(&self, step: &Value) -> Option<&str> {
        self.matching(step)
            .find(|shape| shape.role == Some(Role::Mint))
            .and_then(|shape| shape.token.as_deref())
    }

    pub(crate) fn revokes(&self, step: &Value, token: &str) -> bool {
        is_the_revoke_of(step, token)
            && self
                .matching(step)
                .any(|shape| shape.role == Some(Role::Revoke) && shape.token.as_deref() == Some(token))
    }

    pub(crate) fn labelled(&self, step: &Value, label: &str) -> bool {
        self.matching(step).any(|shape| shape.label.as_deref() == Some(label))
    }
}

fn first_difference(expected: &Value, actual: &Value) -> Option<(String, Value, Value)> {
    let (Some(expected), Some(actual)) = (expected.as_object(), actual.as_object()) else {
        return Some((String::from("value"), expected.clone(), actual.clone()));
    };
    let keys: BTreeSet<&String> = expected.keys().chain(actual.keys()).collect();
    keys.into_iter().find_map(|key| {
        let (left, right) = (expected.get(key), actual.get(key));
        (left != right).then(|| {
            (
                key.clone(),
                left.cloned().unwrap_or(Value::Null),
                right.cloned().unwrap_or(Value::Null),
            )
        })
    })
}

fn agreement(expected: &Value, actual: &Value) -> usize {
    match (expected.as_object(), actual.as_object()) {
        (Some(expected), Some(actual)) => expected
            .iter()
            .filter_map(|(key, value)| actual.get(key).map(|other| (key, other == value)))
            .map(|(key, equal)| match (equal, key.as_str()) {
                (true, "name") => 1000,
                (true, _) => 10,
                (false, _) => 1,
            })
            .sum(),
        _ => 0,
    }
}

pub(crate) fn nearest<'a>(
    candidates: impl Iterator<Item = &'a Value>,
    actual: &Value,
) -> Option<&'a Value> {
    candidates
        .map(|candidate| (agreement(candidate, actual), candidate))
        .filter(|(score, _)| *score > 0)
        .max_by_key(|(score, _)| *score)
        .map(|(_, candidate)| candidate)
}

pub(crate) fn review_request(file: &str, what: &str, actual: &Value) -> String {
    format!("review {what} and add it to {file}: {actual}")
}

pub(crate) fn describe_difference(expected: Option<&Value>, actual: &Value) -> String {
    match expected.and_then(|expected| first_difference(expected, actual)) {
        Some((field, expected, actual)) => {
            format!("the field {field} is {actual} where the nearest reviewed shape has {expected}")
        }
        None => String::from("no reviewed shape resembles it"),
    }
}

pub(crate) fn step_without_reviewed_shape(shapes: &Shapes, step: &Value) -> String {
    let near = nearest(shapes.steps.iter().map(|shape| &shape.step), step);
    format!(
        "{}; {}",
        describe_difference(near, step),
        review_request(STEPS_FILE, "the new step shape", step)
    )
}

pub(crate) fn job_without_reviewed_shape(shapes: &Shapes, scope: &Value) -> String {
    format!(
        "{}; {}",
        describe_difference(nearest(shapes.jobs.iter().map(|reviewed| &reviewed.shape), scope), scope),
        review_request(JOBS_FILE, "the new job shape", scope)
    )
}

pub(crate) fn workflow_without_reviewed_shape(shapes: &Shapes, parts: &Value) -> String {
    format!(
        "{}; {}",
        describe_difference(nearest(shapes.workflows.iter().map(|reviewed| &reviewed.shape), parts), parts),
        review_request(WORKFLOWS_FILE, "the new workflow shape", parts)
    )
}
