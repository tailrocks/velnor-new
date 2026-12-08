// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::report::{Cache, Hit, LaneMetrics, SaveOutcome};
use serde::Deserialize;
use serde_json::Value;

const SAVE_RECHECK_PREFIXES: [&str; 3] = [
    "private_recheck_",
    "private_asset_recheck_",
    "private_asset_producer_recheck_",
];

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CachePlan {
    family: String,
    root: Option<String>,
    restore_step: String,
    #[serde(default)]
    save_step: Option<String>,
    #[serde(default)]
    save_key_step: Option<String>,
    #[serde(default)]
    not_generated: Option<String>,
}

fn no_crate_selected(steps: &Value, lane_modes: Option<&str>) -> bool {
    if let Some(modes) = lane_modes {
        let mut modes = modes.split_whitespace().peekable();
        return modes.peek().is_some() && modes.all(|mode| mode == "none");
    }
    let mode = [&steps["replan"], &steps["plan"]]
        .into_iter()
        .find_map(|step| {
            step["outputs"]["rust_root_mode"]
                .as_str()
                .filter(|mode| !mode.is_empty())
        });
    steps["plan"]["outcome"] == "success" && mode == Some("none")
}

pub(crate) fn privacy_unavailable(steps: &Value, lane_modes: Option<&str>) -> bool {
    let step = &steps["private_repo"];
    if step.is_null() {
        false
    } else if step["outcome"] == "skipped" {
        !no_crate_selected(steps, lane_modes)
    } else {
        let outputs = &step["outputs"];
        step["outcome"] != "success"
            || outputs["unavailable"] == "true"
            || !matches!(outputs["private"].as_str(), Some("true" | "false"))
    }
}

pub(crate) fn unavailable_rechecks(steps: &Value) -> impl Iterator<Item = &str> {
    steps.as_object().into_iter().flat_map(|entries| {
        entries.iter().filter_map(|(id, step)| {
            SAVE_RECHECK_PREFIXES
                .iter()
                .any(|prefix| id.starts_with(prefix))
                .then_some(step)
                .filter(|step| step["outcome"] != "skipped")
                .filter(|step| step["outputs"]["unavailable"] == "true")
                .map(|_| id.as_str())
        })
    })
}

pub(crate) fn apply_step_evidence(
    metrics: &mut LaneMetrics,
    steps: &Value,
    lane_modes: Option<&str>,
) {
    metrics.verification_errors.extend(
        unavailable_rechecks(steps)
            .map(|id| format!("{id}: save-time repository visibility lookup was unavailable")),
    );
    metrics.privacy_unavailable = privacy_unavailable(steps, lane_modes);
}

pub(crate) fn observe_caches(
    plans: Vec<CachePlan>,
    steps: &Value,
    saving: bool,
) -> (Vec<Cache>, Vec<String>) {
    let mut errors = Vec::new();
    if !steps.is_object() {
        errors.push("Cache restore evidence must be a steps object".to_owned());
    }
    let caches = plans
        .into_iter()
        .map(|plan| {
            let evidence = restore(&steps[&plan.restore_step]);
            if let Err(error) = &evidence {
                errors.push(format!("{}: {error}", plan.restore_step));
            }
            let (requested_key, matched_key, hit) = evidence.unwrap_or_default();
            let save = match plan.save_step.as_deref() {
                Some(step) if saving => match steps[step]["outcome"].as_str() {
                    Some("failure" | "cancelled") => SaveOutcome::Failed,
                    Some("success") => SaveOutcome::Unknown,
                    _ => SaveOutcome::NotAttempted,
                },
                _ => SaveOutcome::NotAttempted,
            };
            let saved_key = plan
                .save_key_step
                .as_ref()
                .filter(|_| save != SaveOutcome::NotAttempted)
                .map(|id| {
                    steps[id]["outputs"]["key"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned()
                });
            Cache {
                family: plan.family,
                root: plan.root,
                restore_step: plan.restore_step,
                save_step: plan.save_step,
                requested_key,
                saved_key,
                matched_key,
                hit: hit.unwrap_or(Hit::Miss),
                bytes: None,
                usable: false,
                usable_same_lock: false,
                save,
                not_generated: plan.not_generated,
                entry_before_job: None,
            }
        })
        .collect();
    (caches, errors)
}

fn restore(step: &Value) -> Result<(String, Option<String>, Option<Hit>), &'static str> {
    let outputs = step["outputs"]
        .as_object()
        .ok_or("Cache restore outputs are unavailable")?;
    if step["outcome"] == "skipped" && outputs.is_empty() {
        return Ok((String::new(), None, Some(Hit::Miss)));
    }
    if step["outcome"] != "success" {
        return Err("Cache restore outcome is unavailable or unsuccessful");
    }
    let requested = outputs
        .get("cache-primary-key")
        .and_then(Value::as_str)
        .filter(|key| !key.is_empty())
        .ok_or("Cache restore primary key is unavailable")?;
    for key in ["cache-matched-key", "cache-hit"] {
        if outputs.get(key).is_some_and(|value| !value.is_string()) {
            return Err("Cache restore output must be a string");
        }
    }
    let matched = outputs
        .get("cache-matched-key")
        .and_then(Value::as_str)
        .filter(|key| !key.is_empty());
    let exact = outputs
        .get("cache-hit")
        .and_then(Value::as_str)
        .unwrap_or("");
    if !["", "true", "false"].contains(&exact)
        || exact == "true" && matched.is_none_or(|key| !key.eq_ignore_ascii_case(requested))
    {
        return Err("Cache restore hit evidence is inconsistent");
    }
    let hit = match matched {
        Some(key) if exact == "true" || key == requested => Hit::Exact,
        Some(_) => Hit::Fallback,
        None => Hit::Miss,
    };
    Ok((requested.to_owned(), matched.map(str::to_owned), Some(hit)))
}

#[cfg(test)]
mod tests {
    use super::{
        CachePlan, apply_step_evidence, observe_caches, privacy_unavailable, unavailable_rechecks,
    };
    use crate::report::{LaneMetrics, SaveOutcome, check};
    use serde_json::json;

    #[test]
    fn a_restore_and_save_skipped_by_the_privacy_verdict_fail_no_check() {
        let plans = vec![CachePlan {
            family: "sources".to_owned(),
            root: None,
            restore_step: "restore".to_owned(),
            save_step: Some("save".to_owned()),
            save_key_step: None,
            not_generated: None,
        }];
        let steps = json!({
            "restore": {"outcome": "skipped", "outputs": {}},
            "save": {"outcome": "skipped", "outputs": {}},
        });
        let (caches, errors) = observe_caches(plans, &steps, true);
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(caches[0].save, SaveOutcome::NotAttempted);
        let lane = json!({
            "schema": 1,
            "lane": "rust",
            "caches": caches,
            "invocations": [],
            "downloaded": 0,
            "first_cargo_seconds": null,
            "slowest_tests": [],
            "tests_run": null,
            "diagnostics": [],
            "violations": [],
        });
        let metrics: LaneMetrics =
            serde_json::from_value(lane).unwrap_or_else(|error| unreachable!("{error}"));
        let verdict = check(&[metrics]);
        assert!(
            verdict.is_ok(),
            "{}",
            verdict.err().map_or_else(String::new, |e| e.to_string())
        );
    }

    fn skipped_lane(privacy: serde_json::Value) -> LaneMetrics {
        let mut lane = json!({
            "schema": 1,
            "lane": "rust",
            "caches": [],
            "invocations": [],
            "downloaded": 0,
            "first_cargo_seconds": null,
            "slowest_tests": [],
            "tests_run": null,
            "diagnostics": [],
            "violations": [],
        });
        lane["privacy_unavailable"] = privacy;
        serde_json::from_value(lane).unwrap_or_else(|error| unreachable!("{error}"))
    }

    #[test]
    fn an_unavailable_privacy_verdict_fails_the_cache_check() {
        let verdict = check(&[skipped_lane(json!(true))]);
        let message = verdict.err().map_or_default(|e| e.to_string());
        assert!(
            message.contains("privacy lookup was unavailable"),
            "{message}"
        );
        assert!(check(&[skipped_lane(json!(false))]).is_ok());
    }

    #[test]
    fn an_unavailable_save_recheck_fails_the_cache_check_with_its_entry() {
        let steps = json!({
            "private_repo": {"outcome": "success", "outputs": {"private": "true"}},
            "private_recheck_2": {"outcome": "success", "outputs": {"not_public": "false", "unavailable": "true"}},
            "save_sources": {"outcome": "skipped", "outputs": {}}
        });
        assert!(!privacy_unavailable(&steps, None));
        let entries = unavailable_rechecks(&steps).collect::<Vec<_>>();
        assert_eq!(entries, ["private_recheck_2"]);
        let mut lane = skipped_lane(json!(false));
        apply_step_evidence(&mut lane, &steps, None);
        assert_eq!(
            lane.verification_errors,
            ["private_recheck_2: save-time repository visibility lookup was unavailable"]
        );
        assert!(!lane.privacy_unavailable);
        let message = check(&[lane])
            .err()
            .map_or_default(|error| error.to_string());
        assert!(message.contains("private_recheck_2"), "{message}");
    }

    #[test]
    fn an_unavailable_asset_producer_recheck_fails_the_cache_check_with_its_entry() {
        let steps = json!({
            "private_repo": {"outcome": "success", "outputs": {"private": "true"}},
            "private_asset_producer_recheck_0": {"outcome": "success", "outputs": {"unavailable": "true"}}
        });
        let mut lane = skipped_lane(json!(false));
        apply_step_evidence(&mut lane, &steps, None);
        assert_eq!(
            lane.verification_errors,
            [
                "private_asset_producer_recheck_0: save-time repository visibility lookup was unavailable"
            ]
        );
        let message = check(&[lane])
            .err()
            .map_or_default(|error| error.to_string());
        assert!(
            message.contains("private_asset_producer_recheck_0"),
            "{message}"
        );
    }

    #[test]
    fn public_save_recheck_does_not_fail_the_cache_check() {
        let steps = json!({
            "private_repo": {"outcome": "success", "outputs": {"private": "true"}},
            "private_recheck_2": {"outcome": "success", "outputs": {"not_public": "false"}}
        });
        let mut lane = skipped_lane(json!(false));
        apply_step_evidence(&mut lane, &steps, None);
        assert_eq!(lane.verification_errors, Vec::<String>::new());
        assert!(!lane.privacy_unavailable);
        assert!(check(&[lane]).is_ok());
    }

    #[test]
    fn skipped_or_absent_save_rechecks_do_not_fail_the_cache_check() {
        for steps in [
            json!({
                "private_repo": {"outcome": "success", "outputs": {"private": "true"}},
                "private_recheck_2": {"outcome": "skipped", "outputs": {"unavailable": "true"}}
            }),
            json!({
                "private_repo": {"outcome": "success", "outputs": {"private": "true"}}
            }),
        ] {
            let mut lane = skipped_lane(json!(false));
            apply_step_evidence(&mut lane, &steps, None);
            assert_eq!(lane.verification_errors, Vec::<String>::new());
            assert!(!lane.privacy_unavailable);
            assert!(check(&[lane]).is_ok());
        }
    }
}
