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
                candidate.key, name
            );
            format!("'{}'", json.replace('\'', "''"))
        }
        Name::Expression(expression) => format!(
            "format('{{{{\"job_key\":\"{}\",\"job_name\":\"{{0}}\",{rest}}}}}', {expression})",
            candidate.key
        ),
    }
}
