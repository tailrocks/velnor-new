// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;

use serde_json::Value;

use crate::io::TestResult;
use crate::job_trust_boundary_equality::{load, publish_entries};
use crate::job_trust_boundary_exceptions::guard;

fn flow(value: &Value, reversed: bool) -> String {
    match value {
        Value::Object(map) => {
            let mut items: Vec<String> = map.iter().map(|(k, v)| format!("{}: {}", Value::String(k.clone()), flow(v, reversed))).collect();
            if reversed {
                items.reverse();
            }
            format!("{{{}}}", items.join(", "))
        }
        Value::Array(items) => format!("[{}]", items.iter().map(|v| flow(v, reversed)).collect::<Vec<_>>().join(", ")),
        other => other.to_string(),
    }
}

// Value equality is the only normalisation: the same workflow written with its
// keys reversed, in flow style, or re-emitted as block YAML still equals the
// snapshot, after the re-parsed value is proved equal to the original.
#[test]
fn the_same_workflow_written_another_way_is_still_accepted() -> TestResult {
    for entry in publish_entries() {
        let (workflow, dir) = load(entry)?;
        let original_text = fs::read_to_string(dir.join(entry.workflow.split_once('/').ok_or("workflow")?.1))?;
        let spellings = [
            ("original text", original_text),
            ("flow, keys reversed", flow(&workflow, true)),
            ("flow, keys in order", flow(&workflow, false)),
            ("block, re-emitted", serde_saphyr::to_string(&workflow)?),
        ];
        for (label, text) in spellings {
            let reparsed = crate::yaml_tree::document(&text)?;
            assert_eq!(reparsed, workflow, "{label}: the spelling changed the value");
            assert!(guard(&reparsed, entry, &dir), "{label}: {}", entry.workflow);
        }
    }
    Ok(())
}
