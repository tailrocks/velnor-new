// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::json;

use crate::trust_scan::{Context, Ref, refs_of, scan};

fn secret(name: &str) -> Ref {
    Ref::Named(Context::Secrets, name.to_owned())
}

#[test]
fn an_if_string_is_scanned_without_expression_markers() {
    assert_eq!(refs_of(&json!({"if": "secrets.K == 'a'"})), vec![secret("k")]);
    assert_eq!(refs_of(&json!({"name": "secrets.K"})), Vec::<Ref>::new());
}

#[test]
fn every_expression_region_of_a_string_is_scanned() {
    assert_eq!(refs_of(&json!({"run": "${{ github.sha }} and ${{ secrets.K }} and ${{ secrets.L }}"})), vec![secret("k"), secret("l")]);
}

#[test]
fn a_property_that_is_named_like_a_context_is_not_a_reference() {
    assert_eq!(scan("steps.a. secrets"), vec![Ref::Named(Context::Steps, "a".to_owned())]);
    assert_eq!(scan("github.secrets"), Vec::<Ref>::new());
    assert_eq!(scan("a . secrets.K"), Vec::<Ref>::new());
}

#[test]
fn space_around_an_accessor_does_not_hide_the_name() {
    assert_eq!(scan("secrets .K"), vec![secret("k")]);
    assert_eq!(scan("secrets . K"), vec![secret("k")]);
    assert_eq!(scan("secrets [ 'K' ]"), vec![secret("k")]);
    assert_eq!(scan("secrets[\"K\"]"), vec![secret("k")]);
}

#[test]
fn a_context_inside_a_string_literal_is_not_a_reference() {
    assert_eq!(scan("'secrets.K' == 'it''s secrets.L'"), Vec::<Ref>::new());
}

#[test]
fn a_context_without_a_name_is_the_whole_context() {
    assert_eq!(scan("toJSON(secrets)"), vec![Ref::Whole(Context::Secrets)]);
    assert_eq!(scan("secrets[matrix.k]"), vec![Ref::Whole(Context::Secrets)]);
    assert_eq!(scan("SECRETS.K"), vec![secret("k")]);
}
