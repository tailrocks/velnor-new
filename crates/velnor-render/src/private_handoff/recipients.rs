// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt::Write;

use super::producer::{Candidate, Name};
use crate::rules::Value;

pub(super) const KEY_WAIT_MINUTES: u16 = 15;

pub(super) fn value(candidates: &[Candidate], asset_count: usize) -> Value {
    let mut text = String::from("[");
    for (index, candidate) in candidates.iter().enumerate() {
        let earlier: Vec<String> = candidates[..index].iter().map(group).collect();
        let this = group(candidate);
        if !earlier.is_empty() {
            let _ = write!(
                text,
                "${{{{ {this} && ({}) && ',' || '' }}}}",
                earlier.join(" || ")
            );
        }
        let _ = write!(
            text,
            "${{{{ {this} && {} || '' }}}}",
            body(candidate, asset_count)
        );
    }
    text.push(']');
    Value::Expr(text)
}

fn group(candidate: &Candidate) -> String {
    if candidate.selected.is_empty() {
        "true".to_owned()
    } else {
        let selected = candidate.selected.join(" && ");
        format!(
            "({})",
            selected
                .replace("!cancelled() && ", "")
                .replace("!cancelled()", "true")
        )
    }
}

fn body(candidate: &Candidate, asset_count: usize) -> String {
    let assets: Vec<String> = (0..asset_count)
        .filter(|_| candidate.assets)
        .map(|index| index.to_string())
        .collect();
    let rest = format!(
        "\"timeout_minutes\":{},\"assets\":[{}]",
        candidate.timeout_minutes,
        assets.join(",")
    );
    match &candidate.name {
        Name::Plain(name) => {
            let json = format!(
                "{{\"job_key\":\"{}\",\"job_name\":\"{}\",{rest}}}",
                candidate.key,
                escape(name)
            );
            format!("'{}'", json.replace('\'', "''"))
        }
        Name::Expression(expression) => format!(
            "format('{{{{\"job_key\":\"{}\",\"job_name\":\"{{0}}\",{rest}}}}}', {expression})",
            candidate.key
        ),
    }
}

pub(crate) fn escape(text: &str) -> String {
    let mut out = String::new();
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            control if control < ' ' => {
                let _ = write!(out, "\\u{:04x}", u32::from(control));
            }
            other => out.push(other),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::escape;

    #[test]
    fn a_job_name_with_a_quote_a_backslash_or_a_control_character_is_json_escaped() {
        assert_eq!(escape("Check \"a\\b\"\n"), "Check \\\"a\\\\b\\\"\\u000a");
    }
}
