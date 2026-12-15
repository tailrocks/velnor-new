// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value;

use crate::facts::TestResult;
use crate::job_trust_boundary::violations;

const RUST_FETCH_CONDITION: &str = "${{ needs.rust-plan.outputs.rust_root_mode != 'none' && steps.private-token-rust.outputs.token != '' }}";
const IMAGE_FETCH_CONDITION: &str = "${{ !cancelled() && ((github.event_name == 'push' && github.ref == 'refs/heads/main' && github.repository == 'image-private-handoff') || (((github.event_name == 'pull_request' && github.event.pull_request.head.repo.full_name == github.repository && !endsWith(github.actor, '[bot]') && !endsWith(github.event.pull_request.user.login, '[bot]') && contains(github.event.pull_request.labels.*.name, 'image-check') && !((github.event.action == 'edited' && github.event.changes.base == null) || (github.event.action == 'labeled' && github.event.label.name != 'image-check'))) || (github.event_name == 'merge_group' && github.repository == 'image-private-handoff')) && (needs.image-changes.outputs.cluster-svc == 'true' || needs.image-changes.result == 'failure'))) && steps.private-token-image-cluster-svc-build.outputs.token != '' }}";

pub(crate) fn fetch_with_the_signing_key(job: &Value, step: &Value, workflow: &Value) -> bool {
    step["run"]
        .as_str()
        .is_some_and(|run| run.contains("$VELNOR_EXEC\" fetch "))
        && !fetch_checks_own_token(step)
        && (references_signing_key(job) || references_signing_key(&workflow["env"]))
}

fn references_signing_key(value: &Value) -> bool {
    match value {
        Value::String(value) => {
            let normalized: String = value
                .to_ascii_lowercase()
                .chars()
                .filter(|character| !character.is_whitespace())
                .collect();
            [
                "secrets.sources_signing_key",
                "secrets['sources_signing_key']",
                "secrets[\"sources_signing_key\"]",
                "tojson(secrets)",
            ]
            .iter()
            .any(|reference| normalized.contains(reference))
                || computed_secret_index(&normalized)
        }
        Value::Array(values) => values.iter().any(references_signing_key),
        Value::Object(fields) => fields.values().any(references_signing_key),
        _ => false,
    }
}

fn computed_secret_index(value: &str) -> bool {
    let mut remaining = value;
    while let Some((_, index)) = remaining.split_once("secrets[") {
        let Some(quote) = index.chars().next().filter(|c| *c == '\'' || *c == '"') else {
            return true;
        };
        let mut chars = index[quote.len_utf8()..].char_indices().peekable();
        let mut end = None;
        while let Some((offset, character)) = chars.next() {
            if character == quote {
                if chars.peek().is_some_and(|(_, next)| *next == quote) {
                    chars.next();
                } else {
                    end = Some(quote.len_utf8() + offset + quote.len_utf8());
                    break;
                }
            }
        }
        let Some(rest) = end.and_then(|end| index.get(end..)) else {
            return true;
        };
        let Some(rest) = rest.strip_prefix(']') else {
            return true;
        };
        remaining = rest;
    }
    false
}

fn fetch_checks_own_token(step: &Value) -> bool {
    let Some(token) = step["env"]["VELNOR_PRIVATE_TOKEN"].as_str() else {
        return false;
    };
    let Some(id) = token
        .strip_prefix("${{ steps.")
        .and_then(|value| value.strip_suffix(".outputs.token }}"))
        .filter(|id| {
            id.strip_prefix("private-token-").is_some_and(|suffix| {
                !suffix.is_empty()
                    && suffix
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || c == b'-')
            })
        })
    else {
        return false;
    };
    let Some(condition) = step["if"].as_str() else {
        return false;
    };
    condition == format!("${{{{ steps.{id}.outputs.token != '' }}}}")
        || condition == format!("${{{{ always() && steps.{id}.outputs.token != '' }}}}")
        || (id == "private-token-rust" && condition == RUST_FETCH_CONDITION)
        || (id == "private-token-image-cluster-svc-build" && condition == IMAGE_FETCH_CONDITION)
}

fn sealing_job(fetch_if: Option<&str>) -> String {
    let mut fetch = serde_json::json!({
        "name": "fetch",
        "run": ". \"$VELNOR_EXEC\" fetch --manifest-path Cargo.toml",
        "env": { "VELNOR_PRIVATE_TOKEN": "${{ steps.private-token-rust.outputs.token }}" },
    });
    if let Some(condition) = fetch_if {
        fetch["if"] = serde_json::json!(condition);
    }
    let seal = serde_json::json!({
        "name": "seal",
        "env": { "VELNOR_SOURCES_SIGNING_KEY": "${{ secrets.sources_signing_key }}" },
        "run": ". \"$VELNOR_EXEC\" sources seal --into \"$RUNNER_TEMP/velnor-handoff\" --recipients-env VELNOR_SOURCES_RECIPIENTS",
    });
    serde_json::json!({ "jobs": { "j": { "steps": [fetch, seal] } } }).to_string()
}

#[test]
fn a_fetch_without_a_token_gate_in_the_job_that_holds_the_signing_key_is_repository_code()
-> TestResult {
    assert_eq!(
        violations(&sealing_job(None))?,
        vec!["j: \"fetch\" carries a token".to_owned(), "j: \"seal\" carries a token".to_owned()]
    );
    Ok(())
}

#[test]
fn a_fetch_gated_on_its_own_token_is_not_repository_code() -> TestResult {
    crate::job_trust_boundary_helpers::command_layer_only(|| -> TestResult {
        let gated = sealing_job(Some("${{ steps.private-token-rust.outputs.token != '' }}"));
        assert_eq!(violations(&gated)?, Vec::<String>::new());
        let always = sealing_job(Some(
            "${{ always() && steps.private-token-rust.outputs.token != '' }}",
        ));
        assert_eq!(violations(&always)?, Vec::<String>::new());
        Ok(())
    })
}

#[test]
fn a_broader_condition_does_not_gate_the_fetch_on_its_own_token() -> TestResult {
    let broad = sealing_job(Some(
        "${{ steps.private-token-rust.outputs.token != '' || true }}",
    ));
    assert_eq!(
        violations(&broad)?,
        vec!["j: \"fetch\" carries a token".to_owned(), "j: \"seal\" carries a token".to_owned()]
    );
    Ok(())
}

#[test]
fn a_fetch_must_check_the_same_token_it_uses() -> TestResult {
    let workflow = sealing_job(Some("${{ steps.private-token-b.outputs.token != '' }}"));
    assert_eq!(
        violations(&workflow)?,
        vec!["j: \"fetch\" carries a token".to_owned(), "j: \"seal\" carries a token".to_owned()]
    );
    Ok(())
}

#[test]
fn a_non_generated_conjunction_does_not_guard_the_signing_key_fetch() -> TestResult {
    let workflow = sealing_job(Some(
        "${{ success() && steps.private-token-rust.outputs.token != '' }}",
    ));
    assert_eq!(
        violations(&workflow)?,
        vec!["j: \"fetch\" carries a token".to_owned(), "j: \"seal\" carries a token".to_owned()]
    );
    Ok(())
}

#[test]
fn generated_selection_conditions_guard_their_own_fetch_token() -> TestResult {
    crate::job_trust_boundary_helpers::command_layer_only(|| -> TestResult {
        for (condition, id) in [
            (RUST_FETCH_CONDITION, "private-token-rust"),
            (
                IMAGE_FETCH_CONDITION,
                "private-token-image-cluster-svc-build",
            ),
        ] {
            let workflow = sealing_job(Some(condition)).replace("private-token-rust", id);
            assert!(violations(&workflow)?.is_empty(), "{id}");
        }
        Ok(())
    })
}

#[test]
fn signing_key_references_through_brackets_and_json_need_the_token_gate() -> TestResult {
    crate::job_trust_boundary_helpers::command_layer_only(|| -> TestResult {
        for reference in [
            "${{ secrets['sources_signing_key'] }}",
            "${{ secrets[\"sources_signing_key\"] }}",
            "${{ SeCreTs.SOURCES_SIGNING_KEY }}",
            "${{ toJSON(secrets) }}",
        ] {
            let mut workflow: Value = serde_json::from_str(&sealing_job(None))?;
            workflow["jobs"]["j"]["steps"][1]["env"]["VELNOR_SOURCES_SIGNING_KEY"] = reference.into();
            assert_eq!(
                violations(&workflow.to_string())?,
                vec!["j: \"fetch\" carries a token".to_owned(), "j: \"seal\" carries a token".to_owned()],
                "{reference}"
            );
        }
        let mut no_key: Value = serde_json::from_str(&sealing_job(None))?;
        no_key["jobs"]["j"]["steps"][1]["env"]["VELNOR_SOURCES_SIGNING_KEY"] = "".into();
        assert_eq!(violations(&no_key.to_string())?, Vec::<String>::new());
        Ok(())
    })
}

#[test]
fn computed_secret_indices_require_the_signing_key_fetch_gate() -> TestResult {
    crate::job_trust_boundary_helpers::command_layer_only(|| -> TestResult {
        for reference in [
            "${{ secrets[inputs.key] }}",
            "${{ SeCreTs [ format('{0}', inputs.key) ] }}",
            "${{ secrets[inputs.keys[0]] }}",
        ] {
            let mut workflow: Value = serde_json::from_str(&sealing_job(None))?;
            workflow["jobs"]["j"]["steps"][1]["env"]["VELNOR_SOURCES_SIGNING_KEY"] = reference.into();
            assert_eq!(
                violations(&workflow.to_string())?,
                vec!["j: \"fetch\" carries a token".to_owned(), "j: \"seal\" carries a token".to_owned()],
                "{reference}"
            );
            workflow["jobs"]["j"]["steps"][0]["if"] =
                "${{ steps.private-token-rust.outputs.token != '' }}".into();
            assert!(violations(&workflow.to_string())?.is_empty(), "{reference}");
        }
        let mut workflow: Value = serde_json::from_str(&sealing_job(None))?;
        workflow["jobs"]["j"]["steps"][1]["env"]["VELNOR_SOURCES_SIGNING_KEY"] =
            "${{ secrets['unrelated'] }}".into();
        assert_eq!(violations(&workflow.to_string())?, Vec::<String>::new());
        Ok(())
    })
}

#[test]
fn a_signing_key_in_the_workflow_environment_requires_a_token_gate() -> TestResult {
    crate::job_trust_boundary_helpers::command_layer_only(|| -> TestResult {
        let mut workflow: Value = serde_json::from_str(&sealing_job(None))?;
        workflow["jobs"]["j"]["steps"][1]["env"]["VELNOR_SOURCES_SIGNING_KEY"] = "".into();
        assert_eq!(violations(&workflow.to_string())?, Vec::<String>::new());
        workflow["env"] =
            serde_json::json!({"VELNOR_SOURCES_SIGNING_KEY": "${{ secrets.sources_signing_key }}"});
        assert_eq!(
            violations(&workflow.to_string())?,
            vec![
                "j: \"fetch\" carries a token".to_owned(),
                "j: \"seal\" carries a token".to_owned(),
            ]
        );
        Ok(())
    })
}
