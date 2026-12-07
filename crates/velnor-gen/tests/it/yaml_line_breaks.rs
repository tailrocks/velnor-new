// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::declared_fixture::{DECLARED_FILE, TestResult, refusal, rendered_text, workflow};

const BREAKS: [(&str, &str, char); 3] = [
    ("\\u0085", "\\u0085", '\u{85}'),
    ("\\u2028", "\\u2028", '\u{2028}'),
    ("\\u2029", "\\u2029", '\u{2029}'),
];

fn step(fields: &str) -> String {
    workflow(
        "",
        "",
        &format!("\n[[workflow.job]]\nid = \"check\"\n\n[[workflow.job.step]]\n{fields}"),
    )
}

#[test]
fn a_unicode_line_break_in_a_step_name_is_written_as_an_escape() -> TestResult {
    for (toml_escape, yaml_escape, raw) in BREAKS {
        let config = step(&format!("run = \"echo ok\"\nname = \"a{toml_escape}b\"\n"));
        let text = rendered_text(&config, DECLARED_FILE)?;
        assert!(!text.contains(raw), "{yaml_escape}: {text}");
        assert!(text.contains(&format!("\"a{yaml_escape}b\"")), "{text}");
    }
    Ok(())
}

#[test]
fn a_run_value_with_any_yaml_line_break_is_refused() -> TestResult {
    for (toml_escape, _, _) in BREAKS {
        refusal(&step(&format!("run = \"echo a{toml_escape}b\"\n")))?;
    }
    Ok(())
}

#[test]
fn a_carriage_return_after_a_line_feed_in_a_step_name_cannot_reach_a_block_scalar() -> TestResult {
    let config = step("run = \"echo ok\"\nname = \"a\\n\\r  env:\\r    X: y\"\n");
    let text = rendered_text(&config, DECLARED_FILE)?;
    assert!(!text.contains('\r'), "{text}");
    Ok(())
}
