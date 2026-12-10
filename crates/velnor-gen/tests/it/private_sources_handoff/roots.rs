// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value;

use super::{HANDOFF_SECTION, ci, consumers, runs, steps};
use crate::facts::TestResult;

const LIST: &str = "VELNOR_FETCH_MANIFESTS";

fn decoded(hex: &str) -> Option<String> {
    let bytes = (0..hex.len())
        .step_by(2)
        .map(|at| {
            hex.get(at..at + 2)
                .and_then(|pair| u8::from_str_radix(pair, 16).ok())
        })
        .collect::<Option<Vec<u8>>>()?;
    String::from_utf8(bytes).ok()
}

fn always_fetched(step: &Value) -> Vec<String> {
    let run = step["run"].as_str().unwrap_or_default();
    let words: Vec<&str> = run.split_whitespace().collect();
    let named = words
        .windows(2)
        .filter(|pair| pair[0] == "--manifest-path")
        .map(|pair| pair[1].to_owned());
    let listed = step["env"][LIST].as_str().unwrap_or_default();
    let unconditional = listed.split("[\"").skip(1).filter_map(|entry| {
        let (hex, rest) = entry.split_once("\",")?;
        if rest.starts_with("true]") {
            decoded(hex)
        } else {
            None
        }
    });
    named.chain(unconditional).collect()
}

fn own_root(id: &str) -> Option<&'static str> {
    match id {
        "rust-root" => Some("Cargo.toml"),
        "rust-tools" => Some("tools/Cargo.toml"),
        _ => None,
    }
}

#[test]
fn each_consumer_fetches_its_own_root_without_a_condition_and_no_other_root_without_one() -> TestResult {
    let tree = ci(&["Cargo.toml", "tools/Cargo.toml"], HANDOFF_SECTION)?;
    let found = consumers(&tree);
    assert_eq!(found.len(), 2, "{tree}");
    for (id, job) in found {
        let wanted = own_root(id).ok_or_else(|| format!("an unexpected consumer {id}"))?;
        let fetch = steps(job)
            .iter()
            .find(|step| runs(step, "fetch --anonymous"))
            .ok_or("no anonymous fetch")?;
        assert_eq!(always_fetched(fetch), [wanted], "{id}: {fetch}");
    }
    Ok(())
}
