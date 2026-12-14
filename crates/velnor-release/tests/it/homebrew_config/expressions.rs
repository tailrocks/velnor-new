// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_release::{HomebrewError, parse_config};

use super::{keys, platforms, tweaked, with_test};

const EXPRESSION: &str = "${{ secrets.TOKEN }}";

fn field(key: &str, text: String) -> (String, String) {
    (key.to_owned(), text)
}

fn config_fields() -> Vec<(String, String)> {
    vec![
        field("bot_app", tweaked("acme-tap-bot", EXPRESSION)),
        field("name", tweaked("\"widget\"", &format!("\"{EXPRESSION}\""))),
        field("source", tweaked("acme/widget", EXPRESSION)),
        field(
            "signer",
            tweaked(".github/workflows/release.yml", EXPRESSION),
        ),
        field("tag", tweaked("v{{ version }}", EXPRESSION)),
    ]
}

fn formula_fields() -> Vec<(String, String)> {
    let quoted = format!("\"{EXPRESSION}\"");
    vec![
        field("bin", keys(&format!("bin = {quoted}\n"))),
        field("manifest", keys(&format!("manifest = {quoted}\n"))),
        field("depends_on", keys(&format!("depends_on = [{quoted}]\n"))),
        field(
            "conflicts_with",
            keys(&format!("conflicts_with = [{quoted}]\n")),
        ),
        field(
            "linux_packages",
            keys(&format!("linux_packages = [{quoted}]\n")),
        ),
        field(
            "macos_deployment_target",
            keys(&format!("macos_deployment_target = {quoted}\n")),
        ),
        field("platforms", platforms(&format!("linux-x64 = {quoted}\n"))),
        field(
            "test.args",
            with_test(&format!("args = [{quoted}]\nexpect = \"ok\"\n")),
        ),
        field(
            "test.expect",
            with_test(&format!("args = []\nexpect = {quoted}\n")),
        ),
    ]
}

#[test]
fn an_expression_in_any_string_field_is_refused_with_the_name_of_the_field() {
    let table = [config_fields(), formula_fields()].concat();
    for (key, text) in table {
        assert_eq!(
            parse_config(&text),
            Err(HomebrewError::ExpressionInValue {
                key: key.clone(),
                value: EXPRESSION.to_owned(),
            }),
            "{key}"
        );
    }
}
