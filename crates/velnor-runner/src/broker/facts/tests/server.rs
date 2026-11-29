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

#[test]
fn an_http_server_that_is_not_loopback_is_refused_at_admission() {
    for server in [
        "http://github.example.com",
        "http://10.0.0.5:8080",
        "http://[2001:db8::1]",
        "http://localhost.example.com",
    ] {
        let error = facts_with_server(server).expect_err(server);
        assert!(
            matches!(
                error,
                FactsError::Invalid {
                    field: "server_url",
                    ..
                }
            ),
            "{error}"
        );
        assert!(!error.to_string().contains("secret"), "{error}");
    }
    let error = facts_with_server("http://github.example.com/base").expect_err("http");
    assert!(
        error.to_string().contains(
            "the server URL http://github.example.com uses http; the checkout token is sent only over https"
        ),
        "{error}"
    );
}

#[test]
fn a_loopback_http_server_is_admitted() {
    for server in [
        "http://127.0.0.1:8080",
        "http://localhost",
        "http://LOCALHOST:3000/base",
        "http://[::1]:1",
        "https://github.example.com",
        "file:///srv/git",
    ] {
        facts_with_server(server).expect(server);
    }
}
