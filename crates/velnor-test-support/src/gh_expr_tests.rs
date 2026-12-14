// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{Value, evaluate};

fn resolve<'a>(vars: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Result<Value, String> + 'a {
    move |name| {
        vars.iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| Value::Str((*value).to_owned()))
            .ok_or_else(|| format!("unexpected {name}"))
    }
}

#[test]
fn bracket_output_indexing_evaluates_independently_from_dotted_tap() {
    let gate = "${{ steps.verify.outputs['formula-tap'] == 'changed' }}";
    let tap = "${{ steps.verify.outputs.tap }}";
    let both_unchanged = [
        ("steps.verify.outputs.formula-tap", ""),
        ("steps.verify.outputs.tap", "acme/tap"),
    ];
    assert_eq!(
        evaluate(gate, &resolve(&both_unchanged)),
        Ok(Value::Bool(false))
    );
    assert_eq!(
        evaluate(tap, &resolve(&both_unchanged)),
        Ok(Value::Str("acme/tap".to_owned()))
    );
    let changed = [
        ("steps.verify.outputs.formula-tap", "changed"),
        ("steps.verify.outputs.tap", "acme/tap"),
    ];
    assert_eq!(evaluate(gate, &resolve(&changed)), Ok(Value::Bool(true)));
    let tap_is_changed = [
        ("steps.verify.outputs.formula-tap", ""),
        ("steps.verify.outputs.tap", "changed"),
    ];
    assert_eq!(
        evaluate(gate, &resolve(&tap_is_changed)),
        Ok(Value::Bool(false))
    );
    assert_eq!(
        evaluate(
            "${{ steps.verify.outputs['tap'] == 'changed' }}",
            &resolve(&tap_is_changed)
        ),
        Ok(Value::Bool(true))
    );
}

#[test]
fn bracket_indexing_chains_with_dotted_segments_and_rejects_unclosed() {
    let resolver = resolve(&[("steps.verify.outputs.formula-widget-2.ok", "yes")]);
    assert_eq!(
        evaluate(
            "${{ steps.verify['outputs']['formula-widget-2'].ok == 'yes' }}",
            &resolver
        ),
        Ok(Value::Bool(true))
    );
    assert!(evaluate("${{ steps.verify.outputs['formula-tap' }}", &resolver).is_err());
    assert!(evaluate("${{ steps.verify.outputs[] }}", &resolver).is_err());
}
