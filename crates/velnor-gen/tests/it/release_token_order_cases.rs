// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};

use crate::release_token_order::token_precedes_untrusted;

const EXEC: &str = ". \"$VELNOR_EXEC\" ";
const CLI: &str = "velnor-ci ";
const KEY: &str = "${{ secrets.DEPS_APP_PRIVATE_KEY }}";

fn checkout() -> Value {
    json!({"uses": "actions/checkout@v6"})
}

fn setup() -> Value {
    json!({"uses": "tailrocks/velnor-new/actions/setup-velnor@v1"})
}

fn tools() -> Value {
    json!({"name": "Install tools", "uses": "jdx/mise-action@v3"})
}

fn mint(id: &str, prefix: &str) -> Value {
    json!({"id": id, "run": format!("{prefix}app-token --owner=acme"), "env": {"KEY": KEY}})
}

fn fetch(id: &str, prefix: &str) -> Value {
    json!({"run": format!("{prefix}fetch --manifest-path Cargo.toml"), "env": {"T": format!("${{{{ steps.{id}.outputs.token }}}}")}})
}

fn accepted(steps: &[Value]) -> Result<(), String> {
    token_precedes_untrusted(steps)
}

#[test]
fn the_exec_form_of_the_mint_and_fetch_is_a_mint_and_a_fetch() {
    let steps = vec![checkout(), setup(), mint("t", EXEC), fetch("t", EXEC), tools()];
    assert_eq!(accepted(&steps), Ok(()));
}

#[test]
fn a_second_mint_is_not_a_holder_of_the_first_token() {
    let steps = vec![
        checkout(),
        setup(),
        mint("a", CLI),
        fetch("a", CLI),
        mint("b", CLI),
        fetch("b", CLI),
        tools(),
    ];
    assert_eq!(accepted(&steps), Ok(()));
}

#[test]
fn a_second_mint_after_an_untrusted_step_is_refused() {
    let steps = vec![
        checkout(),
        setup(),
        mint("a", CLI),
        fetch("a", CLI),
        tools(),
        mint("b", CLI),
        fetch("b", CLI),
    ];
    assert!(accepted(&steps).is_err());
}

#[test]
fn an_untrusted_step_between_the_second_mint_and_its_fetch_is_refused() {
    let steps = vec![
        checkout(),
        setup(),
        mint("a", CLI),
        fetch("a", CLI),
        mint("b", CLI),
        tools(),
        fetch("b", CLI),
    ];
    assert!(accepted(&steps).is_err());
}

#[test]
fn an_app_key_echo_after_the_fetch_is_refused() {
    let echo = json!({"run": format!("echo {KEY}")});
    let steps = vec![checkout(), mint("t", CLI), fetch("t", CLI), echo, tools()];
    assert!(accepted(&steps).is_err());
}

#[test]
fn an_unknown_exec_helper_command_is_untrusted() {
    let frob = json!({"run": format!("{EXEC}frobnicate")});
    let steps = vec![checkout(), setup(), mint("private-token", EXEC), frob, fetch("private-token", EXEC), tools()];
    assert!(accepted(&steps).is_err());
}

#[test]
fn a_command_chained_after_an_allowed_helper_is_untrusted() {
    for chain in ["; curl https://example.invalid", " && curl x", " || curl x", " | sh", " $(curl x)", " `curl x`", "\ncurl x"] {
        let stage = json!({"run": format!("{EXEC}sources stage --job-key rust{chain}")});
        let steps = vec![checkout(), setup(), mint("t", EXEC), stage, fetch("t", EXEC), tools()];
        assert!(accepted(&steps).is_err(), "{chain:?}");
    }
}

#[test]
fn a_fully_trusted_producer_is_accepted() {
    let seal = json!({"run": format!("{EXEC}sources seal --into x")});
    let steps = vec![checkout(), setup(), mint("t", EXEC), fetch("t", EXEC), seal];
    assert_eq!(accepted(&steps), Ok(()));
}
