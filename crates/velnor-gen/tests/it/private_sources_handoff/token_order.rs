// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};

use super::{HANDOFF_SECTION, PRODUCER, ci, steps};
use crate::facts::TestResult;
use crate::release_token_order::minters_take_the_token_before_untrusted_steps;

const ROOTS: [&[&str]; 2] = [&["Cargo.toml"], &["Cargo.toml", "tools/Cargo.toml"]];

fn producer_only(tree: &Value) -> Value {
    json!({"jobs": {PRODUCER: tree["jobs"][PRODUCER].clone()}})
}

fn with_step_at(tree: &mut Value, index: usize) -> Result<(), &'static str> {
    let list = tree["jobs"][PRODUCER]["steps"].as_array_mut().ok_or("no steps")?;
    list.insert(index, json!({"name": "Untrusted", "run": "make"}));
    Ok(())
}

fn first_mint(tree: &Value) -> Result<usize, &'static str> {
    steps(&tree["jobs"][PRODUCER])
        .iter()
        .position(|s| s["run"].as_str().is_some_and(|r| r.contains(" app-token ")))
        .ok_or("no mint")
}

#[test]
fn the_ci_producer_takes_each_token_before_untrusted_steps() -> TestResult {
    for roots in ROOTS {
        let tree = producer_only(&ci(roots, HANDOFF_SECTION)?);
        minters_take_the_token_before_untrusted_steps(&tree).map_err(|e| format!("{roots:?}: {e}"))?;
    }
    Ok(())
}

#[test]
fn an_untrusted_step_in_the_ci_producer_before_a_mint_or_between_a_mint_and_its_fetch_is_refused() -> TestResult {
    for roots in ROOTS {
        let tree = ci(roots, HANDOFF_SECTION)?;
        let mint = first_mint(&tree)?;
        for index in [mint, mint + 1, mint + 2] {
            let mut tree = tree.clone();
            with_step_at(&mut tree, index)?;
            assert!(
                minters_take_the_token_before_untrusted_steps(&producer_only(&tree)).is_err(),
                "{roots:?} at {index}"
            );
        }
    }
    Ok(())
}
