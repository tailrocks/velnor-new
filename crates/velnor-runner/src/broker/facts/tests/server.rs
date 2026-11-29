// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::super::{FactsError, TrustedFacts};
use super::{github, job, parse, string};

fn facts_with_server(server_url: &str) -> Result<TrustedFacts, FactsError> {
    let mut job = job().expect("job");
    for entry in github(&mut job).expect("github context").iter_mut() {
        if entry["k"].as_str() == Some("server_url") {
            entry["v"] = string(server_url);
        }
    }
    parse(&job)
}

#[test]
fn over_long_server_key_is_refused_at_admission_by_the_facts() {
    let long = format!("https://{}", "a".repeat(250));
    match facts_with_server(&long) {
        Err(FactsError::MirrorKey(message)) => {
            assert!(
                message.contains("is too long for a mirror directory"),
                "{message}"
            );
        }
        other => panic!("an over-long server identity was admitted: {other:?}"),
    }
    let fits = format!("https://{}", "a".repeat(150));
    facts_with_server(&fits).expect("a 150-byte host parses");
}
