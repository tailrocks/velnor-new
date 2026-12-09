// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
// SPDX-FileContributor: tailrocks/velnor-legacy@1b9fc0388925d21ff44ba1be5027684c38c8e4c9 crates/velnor-runner/src/expression/eval.rs

use super::env::{ExprEnv, Function, JobStatus};
use super::error::{ExprError, ParseError};
use super::format::{evaluate_format, to_json};
use super::from_json::parse_from_json;
use super::hash_files::hash_files;
use super::index::evaluate_index;
use super::memory::{MemoryCounter, Origin, Subject};
use super::node::{BinaryOperator, Node};
use super::parser::parse;
use super::value::{
    ArrayValue, ObjectValue, Value, ordinal_ignore_case_contains, ordinal_ignore_case_ends_with,
    ordinal_ignore_case_starts_with,
};
use crate::context_value::{ContextValue, NonFinite};

pub fn evaluate_expression(source: &str, env: &ExprEnv) -> Result<Value, ExprError> {
    match parse(source, env)? {
        None => Ok(Value::Null),
        Some(node) => {
            let mut memory = MemoryCounter::new(Subject::Node(&node));
            evaluate_node(&node, env, &mut memory, 0)
        }
    }
}

pub fn expression_reads_step_state(source: &str, env: &ExprEnv) -> Result<bool, ExprError> {
    Ok(parse(source, env)?.is_some_and(|node| node.reads_step_state()))
}

pub fn check_expression(source: &str, env: &ExprEnv) -> Result<(), ParseError> {
    parse(source, env).map(|_| ())
}

pub fn evaluate_condition(source: &str, env: &ExprEnv) -> Result<bool, ExprError> {
    if source.trim().is_empty() {
        return Ok(env.status == JobStatus::Success);
    }
    Ok(evaluate_expression(source, env)?.is_truthy())
}

pub(crate) fn evaluate_node(
    node: &Node,
    env: &ExprEnv,
    memory: &mut MemoryCounter<'_>,
    depth: usize,
) -> Result<Value, ExprError> {
    let (value, origin) = evaluate_core(node, env, memory, depth)?;
    memory.charge(depth, &value, origin)?;
    Ok(value)
}

fn computed(value: Value) -> (Value, Origin) {
    (value, Origin::Computed)
}

fn evaluate_core(
    node: &Node,
    env: &ExprEnv,
    memory: &mut MemoryCounter<'_>,
    depth: usize,
) -> Result<(Value, Origin), ExprError> {
    let child = depth + 1;
    match node {
        Node::Literal(value) => Ok(computed(value.clone())),
        Node::Wildcard => Ok(computed(Value::String("*".to_string()))),
        Node::NamedValue(root, _) => Ok((env.context(*root), Origin::Context)),
        Node::Not(inner) => Ok(computed(Value::Boolean(
            evaluate_node(inner, env, memory, child)?.is_falsy(),
        ))),
        Node::And(parameters) => {
            let mut result = Value::Null;
            for parameter in parameters {
                result = evaluate_node(parameter, env, memory, child)?;
                if result.is_falsy() {
                    break;
                }
            }
            Ok(computed(result))
        }
        Node::Or(parameters) => {
            let mut result = Value::Null;
            for parameter in parameters {
                result = evaluate_node(parameter, env, memory, child)?;
                if result.is_truthy() {
                    break;
                }
            }
            Ok(computed(result))
        }
        Node::Binary(operator, left, right) => {
            let left = evaluate_node(left, env, memory, child)?;
            let right = evaluate_node(right, env, memory, child)?;
            Ok(computed(Value::Boolean(match operator {
                BinaryOperator::Equal => left.abstract_equal(&right),
                BinaryOperator::NotEqual => left.abstract_not_equal(&right),
                BinaryOperator::GreaterThan => left.abstract_greater_than(&right),
                BinaryOperator::GreaterThanOrEqual => left.abstract_greater_than_or_equal(&right),
                BinaryOperator::LessThan => left.abstract_less_than(&right),
                BinaryOperator::LessThanOrEqual => left.abstract_less_than_or_equal(&right),
            })))
        }
        Node::Index(target, index) => evaluate_index(node, target, index, env, memory, depth),
        Node::Function { function, args, .. } => {
            evaluate_function(node, *function, args, env, memory, depth)
        }
    }
}

fn arity_error() -> ExprError {
    ExprError::evaluation("Invalid number of function arguments")
}

fn evaluate_function(
    node: &Node,
    function: Function,
    args: &[Node],
    env: &ExprEnv,
    memory: &mut MemoryCounter<'_>,
    depth: usize,
) -> Result<(Value, Origin), ExprError> {
    let child = depth + 1;
    match function {
        Function::Contains => Ok(computed(evaluate_contains(args, env, memory, child)?)),
        Function::Format => Ok(computed(evaluate_format(node, args, env, memory, depth)?)),
        Function::StartsWith => Ok(computed(evaluate_affix(
            args,
            env,
            memory,
            child,
            ordinal_ignore_case_starts_with,
        )?)),
        Function::EndsWith => Ok(computed(evaluate_affix(
            args,
            env,
            memory,
            child,
            ordinal_ignore_case_ends_with,
        )?)),
        Function::ToJson => {
            let [value] = args else {
                return Err(arity_error());
            };
            let value = evaluate_node(value, env, memory, child)?;
            Ok(computed(Value::String(to_json(node, &value)?)))
        }
        Function::FromJson => {
            let [value] = args else {
                return Err(arity_error());
            };
            let json = evaluate_node(value, env, memory, child)?.convert_to_string();
            let parsed = parse_from_json(&json).map_err(ExprError::evaluation)?;
            Ok((parsed, Origin::Context))
        }
        Function::HashFiles => {
            let values = args
                .iter()
                .map(|arg| evaluate_node(arg, env, memory, child))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(computed(Value::String(hash_files(
                &env.workspace,
                env.home.as_deref(),
                &values,
                env.hash_files_timeout,
                &env.walk_seam,
            )?)))
        }
        Function::Success => Ok(computed(Value::Boolean(env.status == JobStatus::Success))),
        Function::Always => Ok(computed(Value::Boolean(true))),
        Function::Cancelled => Ok(computed(Value::Boolean(env.status == JobStatus::Cancelled))),
        Function::Failure => Ok(computed(Value::Boolean(env.status == JobStatus::Failure))),
    }
}

fn evaluate_contains(
    args: &[Node],
    env: &ExprEnv,
    memory: &mut MemoryCounter<'_>,
    depth: usize,
) -> Result<Value, ExprError> {
    let [left, right] = args else {
        return Err(arity_error());
    };
    let left = evaluate_node(left, env, memory, depth)?;
    if left.is_primitive() {
        let right = evaluate_node(right, env, memory, depth)?;
        return Ok(Value::Boolean(
            right.is_primitive()
                && ordinal_ignore_case_contains(
                    &left.convert_to_string(),
                    &right.convert_to_string(),
                ),
        ));
    }
    if let Value::Array(array) = &left
        && !array.items().is_empty()
    {
        let right = evaluate_node(right, env, memory, depth)?;
        return Ok(Value::Boolean(
            array.items().iter().any(|item| right.abstract_equal(item)),
        ));
    }
    Ok(Value::Boolean(false))
}

fn evaluate_affix(
    args: &[Node],
    env: &ExprEnv,
    memory: &mut MemoryCounter<'_>,
    depth: usize,
    matches_affix: fn(&str, &str) -> bool,
) -> Result<Value, ExprError> {
    let [left, right] = args else {
        return Err(arity_error());
    };
    let left = evaluate_node(left, env, memory, depth)?;
    if !left.is_primitive() {
        return Ok(Value::Boolean(false));
    }
    let right = evaluate_node(right, env, memory, depth)?;
    Ok(Value::Boolean(
        right.is_primitive()
            && matches_affix(&left.convert_to_string(), &right.convert_to_string()),
    ))
}

pub(crate) fn from_context_value(value: &ContextValue) -> Value {
    match value {
        ContextValue::Null => Value::Null,
        ContextValue::Bool(value) => Value::Boolean(*value),
        ContextValue::Number(value) => Value::Number(value.as_f64().unwrap_or(f64::NAN)),
        ContextValue::BigInteger(value) => Value::Number(value.parse().unwrap_or(f64::NAN)),
        ContextValue::NonFinite(value) => Value::Number(match value {
            NonFinite::NaN => f64::NAN,
            NonFinite::PositiveInfinity => f64::INFINITY,
            NonFinite::NegativeInfinity => f64::NEG_INFINITY,
        }),
        ContextValue::String(value) => Value::String(value.clone()),
        ContextValue::Array(values) => Value::Array(ArrayValue::new(
            values.iter().map(from_context_value).collect(),
        )),
        ContextValue::Object {
            case_sensitive,
            entries,
        } => {
            let entries = entries
                .iter()
                .map(|(name, value)| (name.clone(), from_context_value(value)))
                .collect();
            Value::Object(if *case_sensitive {
                ObjectValue::case_sensitive(entries)
            } else {
                ObjectValue::new(entries)
            })
        }
    }
}
