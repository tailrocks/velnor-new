// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::expr_support::{
    env_with, error_text, eval, exceeded_memory, same_text, template_error_text, text,
};
use anyhow::Result;
use serde_json::{Value, json};
use std::fmt::Write as _;
use velnor_runner::expr::{ExprEnv, RootContext, evaluate_template};

const PAYLOAD_CHARS: usize = 100_000;
const COPIES_THAT_FIT: usize = 52;
const COPIES_THAT_EXCEED: usize = 53;
const TEXT_THAT_FITS: usize = 5_200_000;
const TEXT_THAT_EXCEEDS: usize = 5_300_000;
const TIGHT_PAYLOAD_CHARS: usize = 104_751;
const TIGHT_COPIES: usize = 50;
const TEMPLATE_TEXT_THAT_FITS: usize = 2_200;
const TEMPLATE_TEXT_THAT_EXCEEDS: usize = 2_300;

fn env_with_key(key: &str, value: &str) -> Result<ExprEnv> {
    env_with(&[(RootContext::Env, &format!(r#"{{"{key}":"{value}"}}"#))])
}

fn placeholders(count: usize) -> String {
    let mut out = String::new();
    for index in 0..count {
        let _ = write!(out, "{{{index}}}");
    }
    out
}

fn rebuilt_format(head: &str, count: usize, tail: &str) -> String {
    format!(
        "format('{head}{}{tail}'{})",
        placeholders(count),
        ", env.PAYLOAD".repeat(count)
    )
}

fn template_length(source: &str, env: &ExprEnv) -> Result<usize> {
    Ok(evaluate_template(source, env)?.len())
}

#[test]
fn expr_format_arguments_stop_at_the_budget_after_fifty_two_copies() -> Result<()> {
    let env = env_with_key("PAYLOAD", &"x".repeat(PAYLOAD_CHARS))?;
    let copies = |count: usize| format!("format('{}', env.PAYLOAD)", "{0}".repeat(count));

    assert_eq!(
        text(&copies(COPIES_THAT_FIT), &env)?.len(),
        COPIES_THAT_FIT * PAYLOAD_CHARS
    );
    same_text(
        &error_text(&copies(COPIES_THAT_EXCEED), &env)?,
        &exceeded_memory(&copies(COPIES_THAT_EXCEED)),
    )
}

#[test]
fn expr_template_values_stop_at_the_budget_after_fifty_two_copies() -> Result<()> {
    let env = env_with_key("PAYLOAD", &"x".repeat(PAYLOAD_CHARS))?;
    let template = |count: usize| "${{ env['PAYLOAD'] }}".repeat(count);

    assert_eq!(
        template_length(&template(COPIES_THAT_FIT), &env)?,
        COPIES_THAT_FIT * PAYLOAD_CHARS
    );
    same_text(
        &template_error_text(&template(COPIES_THAT_EXCEED), &env)?,
        &exceeded_memory(&rebuilt_format("", COPIES_THAT_EXCEED, "")),
    )
}

#[test]
fn expr_format_charges_literal_text_of_every_kind() -> Result<()> {
    let cases = [("", 0), ("{0}", 1), ("{{", 1), ("}}", 1)];
    for (suffix, extra) in cases {
        let fits = env_with_key("TEXT", &format!("{}{suffix}", "a".repeat(TEXT_THAT_FITS)))?;
        let exceeds = env_with_key(
            "TEXT",
            &format!("{}{suffix}", "a".repeat(TEXT_THAT_EXCEEDS)),
        )?;
        let expression = "format(env.TEXT, 'x')";

        assert_eq!(
            text(expression, &fits)?.len(),
            TEXT_THAT_FITS + extra,
            "suffix {suffix:?}"
        );
        same_text(
            &error_text(expression, &exceeds)?,
            &exceeded_memory(expression),
        )?;
    }
    Ok(())
}

#[test]
fn expr_format_charges_text_before_it_reads_the_rest_of_the_format() -> Result<()> {
    let env = env_with_key("TEXT", &format!("{}{{{{{{", "a".repeat(TEXT_THAT_EXCEEDS)))?;

    same_text(
        &error_text("format(env.TEXT)", &env)?,
        &exceeded_memory("format(env.TEXT)"),
    )
}

#[test]
fn expr_template_charges_literal_text_before_and_after_a_span() -> Result<()> {
    let env = env_with_key("PAYLOAD", &"x".repeat(TIGHT_PAYLOAD_CHARS))?;
    let spans = "${{ env.PAYLOAD }}".repeat(TIGHT_COPIES);
    let head = |count: usize| format!("{}{spans}", "a".repeat(count));
    let tail = |count: usize| format!("{spans}{}", "a".repeat(count));
    let values = TIGHT_COPIES * TIGHT_PAYLOAD_CHARS;

    assert_eq!(
        template_length(&head(TEMPLATE_TEXT_THAT_FITS), &env)?,
        values + TEMPLATE_TEXT_THAT_FITS
    );
    same_text(
        &template_error_text(&head(TEMPLATE_TEXT_THAT_EXCEEDS), &env)?,
        &exceeded_memory(&rebuilt_format(
            &"a".repeat(TEMPLATE_TEXT_THAT_EXCEEDS),
            TIGHT_COPIES,
            "",
        )),
    )?;
    assert_eq!(
        template_length(&tail(TEMPLATE_TEXT_THAT_FITS), &env)?,
        values + TEMPLATE_TEXT_THAT_FITS
    );
    same_text(
        &template_error_text(&tail(TEMPLATE_TEXT_THAT_EXCEEDS), &env)?,
        &exceeded_memory(&rebuilt_format(
            "",
            TIGHT_COPIES,
            &"a".repeat(TEMPLATE_TEXT_THAT_EXCEEDS),
        )),
    )
}

#[test]
fn expr_memory_error_renders_the_expression_like_the_runner() -> Result<()> {
    let env = env_with_key("TEXT", &"a".repeat(TEXT_THAT_EXCEEDS))?;
    let arguments = "'it''s', (1 == 2) || !true, env['a b'], 1.5, null, GitHub.sha, env.x.*, \
                     env.a-b, Contains('a', 'b') && 0x10 != 16";
    let rendered = "'it''s', ((1 == 2) || !true), env['a b'], 1.5, null, GitHub.sha, env.x[*], \
                    env.a-b, (Contains('a', 'b') && (16 != 16))";

    same_text(
        &error_text(&format!("format(env.TEXT, {arguments})"), &env)?,
        &exceeded_memory(&format!("format(env.TEXT, {rendered})")),
    )
}

type EnvBuilder = fn(usize) -> Result<ExprEnv>;

fn flat_text_env(units: usize) -> Result<ExprEnv> {
    env_with_key("TEXT", &"a".repeat(units))
}

fn nested_text_env(units: usize) -> Result<ExprEnv> {
    env_with(&[(
        RootContext::Env,
        &format!(r#"{{"A":{{"K":"{}"}}}}"#, "a".repeat(units)),
    )])
}

#[test]
fn expr_wildcard_projection_charges_the_strings_it_copies() -> Result<()> {
    let cases: [(&str, &str, EnvBuilder); 2] = [
        ("env.*", "env[*]", flat_text_env),
        ("env.*.K", "env[*].K", nested_text_env),
    ];
    for (expression, rendered, build) in cases {
        eval(expression, &build(TEXT_THAT_FITS)?)?;
        same_text(
            &error_text(expression, &build(TEXT_THAT_EXCEEDS)?)?,
            &exceeded_memory(rendered),
        )?;
    }
    Ok(())
}

const COMPARISON: &str = "(env.J == 'x')";
const COMPARISON_SOURCE: &str = "env.J == 'x'";
const STRING_UNITS_OVER_THE_BUDGET: usize = 6_000_000;
const STRING_UNITS_UNDER_THE_BUDGET: usize = 4_000_000;
const NODE_UNITS_THAT_FIT: usize = 5_242_829;
const NODE_UNITS_THAT_EXCEED: usize = 5_242_830;
const OPERAND_UNITS_THAT_FIT: usize = 2_500_000;
const OPERAND_UNITS_THAT_EXCEED: usize = 3_000_000;
const TRIPLED_UNITS_THAT_FIT: usize = 800_000;
const TRIPLED_UNITS_THAT_EXCEED: usize = 900_000;
const RELEASED_UNITS: usize = 5_000_000;
const PARSED_UNITS_THAT_EXCEED: usize = 3_000_000;
const PARSED_UNITS_THAT_FIT: usize = 1_000_000;
const AND_UNITS_THAT_FIT: usize = 2_000_000;
const OR_UNITS_THAT_FIT: usize = 3_000_000;
const PROJECTED_ENTRIES: usize = 100;
const FLAT_PROJECTION_UNITS_THAT_FIT: usize = 5_242_391;
const NESTED_PROJECTION_UNITS_THAT_FIT: usize = 5_242_003;

fn env_with_pair(units: usize) -> Result<ExprEnv> {
    env_with(&[(
        RootContext::Env,
        &format!(r#"{{"A":"{0}","B":"{0}"}}"#, "a".repeat(units)),
    )])
}

#[test]
fn a_context_string_over_the_budget_fails_at_its_own_node() -> Result<()> {
    let env = env_with_key("J", &"j".repeat(STRING_UNITS_OVER_THE_BUDGET))?;

    same_text(
        &error_text(COMPARISON_SOURCE, &env)?,
        &exceeded_memory(COMPARISON),
    )
}

#[test]
fn a_context_string_under_the_budget_still_compares() -> Result<()> {
    let env = env_with_key("J", &"j".repeat(STRING_UNITS_UNDER_THE_BUDGET))?;

    assert_eq!(text(COMPARISON_SOURCE, &env)?, "false");
    Ok(())
}

#[test]
fn the_largest_context_string_that_fits_one_node_still_compares() -> Result<()> {
    let env = env_with_key("J", &"j".repeat(NODE_UNITS_THAT_FIT))?;

    assert_eq!(text(COMPARISON_SOURCE, &env)?, "false");
    Ok(())
}

#[test]
fn the_smallest_context_string_that_exceeds_one_node_fails() -> Result<()> {
    let env = env_with_key("J", &"j".repeat(NODE_UNITS_THAT_EXCEED))?;

    same_text(
        &error_text(COMPARISON_SOURCE, &env)?,
        &exceeded_memory(COMPARISON),
    )
}

#[test]
fn operands_that_each_fit_fail_when_held_together() -> Result<()> {
    let expression = "env.A == env.B";

    assert_eq!(
        text(expression, &env_with_pair(OPERAND_UNITS_THAT_FIT)?)?,
        "true"
    );
    same_text(
        &error_text(expression, &env_with_pair(OPERAND_UNITS_THAT_EXCEED)?)?,
        &exceeded_memory("(env.A == env.B)"),
    )
}

#[test]
fn a_nested_function_result_is_charged_at_its_own_depth() -> Result<()> {
    let expression = "format('{0}{0}{0}', env.A) == format('{0}{0}{0}', env.B)";
    let rendered = "(format('{0}{0}{0}', env.A) == format('{0}{0}{0}', env.B))";

    assert_eq!(
        text(expression, &env_with_pair(TRIPLED_UNITS_THAT_FIT)?)?,
        "true"
    );
    same_text(
        &error_text(expression, &env_with_pair(TRIPLED_UNITS_THAT_EXCEED)?)?,
        &exceeded_memory(rendered),
    )
}

#[test]
fn a_finished_subtree_is_released_once_its_parent_is_evaluated() -> Result<()> {
    let env = env_with_pair(RELEASED_UNITS)?;

    assert_eq!(text("format('{0}', env.A) == 'x'", &env)?, "false");
    Ok(())
}

#[test]
fn a_template_span_is_charged_like_an_expression() -> Result<()> {
    let env = env_with_key("J", &"j".repeat(STRING_UNITS_OVER_THE_BUDGET))?;

    same_text(
        &template_error_text("${{ env.J == 'x' }}", &env)?,
        &exceeded_memory(COMPARISON),
    )
}

fn env_with_json_text(units: usize) -> Result<ExprEnv> {
    env_with_key("J", &format!(r#"\"{}\""#, "j".repeat(units)))
}

#[test]
fn expr_from_json_result_stays_charged_while_its_source_is_held() -> Result<()> {
    let expression = "fromJSON(env.J) == 'x'";

    assert_eq!(
        text(expression, &env_with_json_text(PARSED_UNITS_THAT_FIT)?)?,
        "false"
    );
    same_text(
        &error_text(expression, &env_with_json_text(PARSED_UNITS_THAT_EXCEED)?)?,
        &exceeded_memory("(fromJSON(env.J) == 'x')"),
    )
}

#[test]
fn expr_logical_operators_release_their_operands_once_they_have_a_result() -> Result<()> {
    let cases = [
        ("env.A && env.B", AND_UNITS_THAT_FIT),
        ("env.A || env.B", OR_UNITS_THAT_FIT),
    ];
    for (expression, units) in cases {
        assert_eq!(
            text(expression, &env_with_pair(units)?)?.len(),
            units,
            "{expression}"
        );
    }
    Ok(())
}

fn env_with_projection(units: usize, entry: fn(usize) -> Value) -> Result<ExprEnv> {
    let entries: serde_json::Map<String, Value> = (0..PROJECTED_ENTRIES)
        .map(|index| (format!("v{index}"), entry(index)))
        .collect();
    env_with(&[
        (
            RootContext::Env,
            &json!({ "J": "j".repeat(units) }).to_string(),
        ),
        (RootContext::Vars, &Value::Object(entries).to_string()),
    ])
}

#[test]
fn expr_wildcard_projection_is_charged_by_the_pointers_it_holds() -> Result<()> {
    let cases: [(&str, &str, usize, fn(usize) -> Value); 2] = [
        (
            "vars.* == env.J",
            "(vars[*] == env.J)",
            FLAT_PROJECTION_UNITS_THAT_FIT,
            |_| json!(""),
        ),
        (
            "vars.*.a == env.J",
            "(vars[*].a == env.J)",
            NESTED_PROJECTION_UNITS_THAT_FIT,
            |_| json!({"a": ""}),
        ),
    ];
    for (expression, rendered, fits, entry) in cases {
        assert_eq!(
            text(expression, &env_with_projection(fits, entry)?)?,
            "false"
        );
        same_text(
            &error_text(expression, &env_with_projection(fits + 1, entry)?)?,
            &exceeded_memory(rendered),
        )?;
    }
    Ok(())
}

#[test]
fn expr_memory_counts_a_string_in_utf16_units() -> Result<()> {
    let cases = [
        ("\u{20ac}", NODE_UNITS_THAT_FIT, 0),
        (
            "\u{1f600}",
            NODE_UNITS_THAT_FIT / 2,
            NODE_UNITS_THAT_FIT % 2,
        ),
    ];
    for (character, copies, padding) in cases {
        let string = |padding: usize| {
            env_with_key(
                "J",
                &format!("{}{}", character.repeat(copies), "a".repeat(padding)),
            )
        };

        assert_eq!(text(COMPARISON_SOURCE, &string(padding)?)?, "false");
        same_text(
            &error_text(COMPARISON_SOURCE, &string(padding + 1)?)?,
            &exceeded_memory(COMPARISON),
        )?;
    }
    Ok(())
}
