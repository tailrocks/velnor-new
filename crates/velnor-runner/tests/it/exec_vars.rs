// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use anyhow::Result;
use serde_json::json;

use crate::exec_builder::{expression, job, mapping, run, run_message, with};
use crate::exec_support::Scratch;

#[test]
fn vars_reach_run_env_and_if_of_a_step() -> Result<()> {
    let scratch = Scratch::new()?;
    let mut message = job(vec![
        run("a", "echo \"x=${{ vars.X }}\""),
        with(
            run("b", "echo \"env=$V\""),
            "Environment",
            mapping(&[("V", expression("vars.X"))]),
        ),
        with(
            run("c", "echo conditional-ran"),
            "Condition",
            json!("vars.X == '1'"),
        ),
    ]);
    message["ContextData"] = json!({"vars": {"t": 2, "d": [{"k": "X", "v": "1"}]}});

    let ran = run_message(&scratch, &message)?;

    assert_eq!(ran.code, Some(0), "{}{}", ran.stdout, ran.stderr);
    assert!(ran.has_line("x=1"), "{}", ran.stdout);
    assert!(ran.has_line("env=1"), "{}", ran.stdout);
    assert!(ran.has_line("conditional-ran"), "{}", ran.stdout);
    Ok(())
}
