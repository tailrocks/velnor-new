// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::*;

fn pair(name: &str, value: Value) -> (String, Value) {
    (name.to_owned(), value)
}

#[test]
fn a_job_env_value_that_reads_a_secret_or_a_token_is_dropped() {
    let env = vec![
        pair("A", Value::Expr("${{ secrets.DEPS_KEY }}".to_owned())),
        pair("B", Value::Text("${{ github.token }}".to_owned())),
        pair(
            "C",
            Value::BoundedExpr {
                text: "${{ steps.app-token.outputs.token }}".to_owned(),
                max_bytes: 64,
            },
        ),
    ];
    assert!(without_secrets(env).is_empty());
}

#[test]
fn constants_and_plan_output_expressions_stay_in_the_job_env() {
    let env = vec![
        pair("VELNOR_MBX_REPORTS", Value::Text("true".to_owned())),
        pair(
            "MODE",
            Value::Expr("${{ steps.plan.outputs.rust_root_mode }}".to_owned()),
        ),
        pair("N", Value::Int(3)),
    ];
    assert_eq!(without_secrets(env.clone()), env);
}
