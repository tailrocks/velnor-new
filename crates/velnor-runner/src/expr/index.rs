// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
// SPDX-FileContributor: tailrocks/velnor-legacy@1b9fc0388925d21ff44ba1be5027684c38c8e4c9 crates/velnor-runner/src/expression/eval.rs

use super::env::ExprEnv;
use super::error::ExprError;
use super::eval::evaluate_node;
use super::memory::{MIN_OBJECT_BYTES, MemoryCounter, Origin, Subject};
use super::node::Node;
use super::value::{ArrayValue, ObjectValue, Value};

enum Collection {
    Array(ArrayValue),
    Object(ObjectValue),
}

pub(crate) fn evaluate_index(
    node: &Node,
    target: &Node,
    index: &Node,
    env: &ExprEnv,
    evaluation: &mut MemoryCounter<'_>,
    depth: usize,
) -> Result<(Value, Origin), ExprError> {
    let child = depth + 1;
    let left = evaluate_node(target, env, evaluation, child)?;
    let is_wildcard = matches!(index, Node::Wildcard);

    let collection = match left {
        Value::Array(array) => Collection::Array(array),
        Value::Object(object) => Collection::Object(object),
        _ => {
            return Ok((
                if is_wildcard {
                    Value::Array(ArrayValue::filtered(Vec::new()))
                } else {
                    Value::Null
                },
                Origin::Computed,
            ));
        }
    };

    let key = evaluate_node(index, env, evaluation, child)?;
    let key = (!is_wildcard).then_some(key);

    match collection {
        Collection::Array(array) if array.is_filtered() => {
            filtered_index(node, &array, key.as_ref())
        }
        Collection::Object(object) => object_index(node, &object, key.as_ref()),
        Collection::Array(array) => array_index(node, &array, key.as_ref()),
    }
}

const POINTER_BYTES: usize = 8;

fn projection(node: &Node) -> Result<MemoryCounter<'_>, ExprError> {
    let mut memory = MemoryCounter::new(Subject::Node(node));
    memory.add_bytes(MIN_OBJECT_BYTES)?;
    Ok(memory)
}

fn project<'a>(
    values: impl IntoIterator<Item = &'a Value>,
    memory: &mut MemoryCounter<'_>,
    result: &mut Vec<Value>,
) -> Result<(), ExprError> {
    for value in values {
        memory.add_bytes(POINTER_BYTES)?;
        if let Value::String(text) = value {
            memory.add(text)?;
        }
        result.push(value.clone());
    }
    Ok(())
}

fn filtered_index(
    node: &Node,
    array: &ArrayValue,
    key: Option<&Value>,
) -> Result<(Value, Origin), ExprError> {
    let mut memory = MemoryCounter::new(Subject::Node(node));
    let mut result = Vec::new();
    for item in array.items() {
        match (item, key) {
            (Value::Object(nested), None) => project(
                nested.entries().iter().map(|(_, value)| value),
                &mut memory,
                &mut result,
            )?,
            (Value::Object(nested), Some(key)) => {
                if let Some(value) = string_index(key).and_then(|key| nested.get(&key)) {
                    project([value], &mut memory, &mut result)?;
                }
            }
            (Value::Array(nested), None) => {
                project(nested.items(), &mut memory, &mut result)?;
            }
            (Value::Array(nested), Some(key)) => {
                if let Some(value) = integer_index(key).and_then(|index| nested.items().get(index))
                {
                    project([value], &mut memory, &mut result)?;
                }
            }
            _ => {}
        }
    }
    let bytes = POINTER_BYTES * result.len();
    Ok((
        Value::Array(ArrayValue::filtered(result)),
        Origin::Projection(bytes),
    ))
}

fn object_index(
    node: &Node,
    object: &ObjectValue,
    key: Option<&Value>,
) -> Result<(Value, Origin), ExprError> {
    let Some(key) = key else {
        let mut memory = projection(node)?;
        let mut values = Vec::new();
        project(
            object.entries().iter().map(|(_, value)| value),
            &mut memory,
            &mut values,
        )?;
        return Ok(projected(values));
    };
    Ok((
        string_index(key)
            .and_then(|key| object.get(&key).cloned())
            .unwrap_or(Value::Null),
        Origin::Context,
    ))
}

fn array_index(
    node: &Node,
    array: &ArrayValue,
    key: Option<&Value>,
) -> Result<(Value, Origin), ExprError> {
    let Some(key) = key else {
        let mut memory = projection(node)?;
        let mut values = Vec::new();
        project(array.items(), &mut memory, &mut values)?;
        return Ok(projected(values));
    };
    Ok((
        integer_index(key)
            .and_then(|index| array.items().get(index).cloned())
            .unwrap_or(Value::Null),
        Origin::Context,
    ))
}

fn projected(values: Vec<Value>) -> (Value, Origin) {
    let bytes = MIN_OBJECT_BYTES + POINTER_BYTES * values.len();
    (
        Value::Array(ArrayValue::filtered(values)),
        Origin::Projection(bytes),
    )
}

fn string_index(value: &Value) -> Option<String> {
    value.is_primitive().then(|| value.convert_to_string())
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the value is checked to be a non-negative integer no greater than i32::MAX"
)]
fn integer_index(value: &Value) -> Option<usize> {
    let index = value.convert_to_number();
    if index.is_nan() || index < 0.0 {
        return None;
    }
    let index = index.floor();
    (index <= f64::from(i32::MAX)).then_some(index as usize)
}
