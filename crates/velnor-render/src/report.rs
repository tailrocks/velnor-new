// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::rules::{RenderedStep, Value};
use crate::steps::{DOWNLOAD_ARTIFACT, UPLOAD_ARTIFACT};
use velnor_model::{CACHE_CHECK, CacheKey, CacheVerdict, JobId, StepKind};

const REPORT_STEP: &str = "report_cache_metrics";

pub(crate) fn cache_id(key: &CacheKey, restore: bool) -> String {
    if let CacheKey::Sources { lane, .. } = key
        && !restore
    {
        return crate::gate::sources_save_step(lane.slug());
    }
    let root = match key {
        CacheKey::Tools { .. } => None,
        CacheKey::Sources { lane: root, .. }
        | CacheKey::Target { root, .. }
        | CacheKey::Delta { root, .. } => Some(root),
    };
    let family = if key.family() == "tools" {
        "tools"
    } else if key.family() == "sources" {
        "sources"
    } else {
        key.family()
    };
    format!(
        "{}{}{}",
        if restore { "" } else { "save_" },
        family,
        root.map_or_else(String::new, |root| format!("_{}", root.slug()))
    )
}

pub(crate) fn lane(kind: &StepKind, test_id: Option<String>) -> RenderedStep {
    let StepKind::ReportCaches {
        caches,
        saved,
        node_tools,
        saved_keys,
        not_generated,
        unsuppressed,
        ..
    } = kind
    else {
        return RenderedStep::generated();
    };
    let caches: Vec<_> = caches.iter().map(|key| {
        let root = match key { CacheKey::Tools { .. } | CacheKey::Sources { .. } => None, CacheKey::Target { root, .. } | CacheKey::Delta { root, .. } => Some(root.label().to_owned()) };
        let tools = matches!(key, CacheKey::Tools { .. });
        let step = |restore: bool, node: bool, id: &str| if tools && node { id.to_owned() } else { cache_id(key, restore) };
        let mut plan = serde_json::json!({"family":key.family(),"root":root,"restore_step":step(true, node_tools.restore, crate::gate::TOOLS_RESTORED_STEP)});
        let saves = if tools {
            node_tools.save || saved.iter().any(|saved| saved.family() == "tools")
        } else {
            saved.contains(key)
        };
        if saves {
            plan["save_step"] = serde_json::Value::String(step(false, node_tools.save, crate::gate::TOOLS_SAVED_STEP));
            let saved_key = match key {
                CacheKey::Tools { .. } => node_tools.saved_key.then(|| crate::gate::TOOLS_SAVED_KEY_STEP.to_owned()),
                _ => saved_keys.then(|| crate::cache_upload::key_id(key)).flatten(),
            };
            if let Some(id) = saved_key {
                plan["save_key_step"] = serde_json::Value::String(id);
            }
        }
        if let (false, false, Some(reason)) = (tools, unsuppressed.contains(key), not_generated) {
            plan["not_generated"] = serde_json::Value::String(reason.to_owned());
        }
        plan
    }).collect();
    RenderedStep {
        id: Some(REPORT_STEP.to_owned()),
        name: "Report cache telemetry".to_owned(),
        continue_on_error: true,
        run: Some("velnor-ci report".to_owned()),
        env: vec![
            (
                "VELNOR_REPORT_CACHES".to_owned(),
                Value::Text(
                    serde_json::Value::Array(caches)
                        .to_string()
                        .replace('$', "\\u0024"),
                ),
            ),
            (
                "VELNOR_REPORT_STEPS".to_owned(),
                Value::Expr("${{ toJSON(steps) }}".to_owned()),
            ),
            (
                "VELNOR_REPORT_DEFAULT_BRANCH".to_owned(),
                Value::Expr("${{ github.event.repository.default_branch }}".to_owned()),
            ),
        ]
        .into_iter()
        .chain(test_id.map(|id| {
            (
                "VELNOR_TESTS_RUN".to_owned(),
                Value::Expr(format!("${{{{ steps.{id}.outputs.tests_run }}}}")),
            )
        }))
        .collect(),
        ..RenderedStep::generated()
    }
}

pub(crate) fn artifact(upload: bool) -> RenderedStep {
    RenderedStep {
        condition: upload.then(|| format!("steps.{REPORT_STEP}.outcome == 'success'")),
        continue_on_error: upload,
        name: if upload {
            "Upload cache metrics"
        } else {
            "Download cache metrics"
        }
        .to_owned(),
        uses: Some(
            if upload {
                UPLOAD_ARTIFACT
            } else {
                DOWNLOAD_ARTIFACT
            }
            .to_owned(),
        ),
        with: if upload {
            vec![
                (
                    "name".to_owned(),
                    Value::Expr("ci-metrics-${{ github.job }}".to_owned()),
                ),
                (
                    "path".to_owned(),
                    Value::Expr("${{ runner.temp }}/ci-metrics.json".to_owned()),
                ),
                (
                    "if-no-files-found".to_owned(),
                    Value::Text("error".to_owned()),
                ),
                ("retention-days".to_owned(), Value::Int(3)),
                ("overwrite".to_owned(), Value::Bool(true)),
            ]
        } else {
            vec![
                ("pattern".to_owned(), Value::Text("ci-metrics-*".to_owned())),
                (
                    "path".to_owned(),
                    Value::Expr("${{ runner.temp }}/ci-metrics".to_owned()),
                ),
            ]
        },
        ..RenderedStep::generated()
    }
}
pub(crate) fn download(verdict: &CacheVerdict) -> RenderedStep {
    RenderedStep {
        continue_on_error: matches!(verdict, CacheVerdict::PublishesCheck { .. }),
        ..artifact(false)
    }
}

pub(crate) fn check(
    needs_max_bytes: usize,
    trusted_api: bool,
    verdict: &CacheVerdict,
) -> RenderedStep {
    let (run, publish) = match verdict {
        CacheVerdict::FailsStep => (
            "velnor-ci report --check \"$RUNNER_TEMP/ci-metrics\"".to_owned(),
            Vec::new(),
        ),
        CacheVerdict::PublishesCheck {
            producers,
            own_status,
        } => (
            format!(
                "velnor-ci report --check \"$RUNNER_TEMP/ci-metrics\" --check-run {CACHE_CHECK}"
            ),
            vec![
                (
                    "VELNOR_REPORT_PRODUCERS".to_owned(),
                    Value::Text(
                        producers
                            .iter()
                            .map(JobId::as_str)
                            .collect::<Vec<_>>()
                            .join(","),
                    ),
                ),
                (
                    "VELNOR_REPORT_HEAD_SHA".to_owned(),
                    Value::Expr(
                        "${{ github.event.pull_request.head.sha || github.sha }}".to_owned(),
                    ),
                ),
            ]
            .into_iter()
            .chain(own_status.then(|| {
                (
                    "VELNOR_REPORT_JOB_STATUS".to_owned(),
                    Value::Expr("${{ job.status }}".to_owned()),
                )
            }))
            .collect(),
        ),
    };
    RenderedStep {
        name: "Check cache waste".to_owned(),
        run: Some(run),
        continue_on_error: !publish.is_empty(),
        env: vec![(
            "VELNOR_REPORT_NEEDS".to_owned(),
            Value::BoundedExpr {
                text: "${{ toJSON(needs) }}".to_owned(),
                max_bytes: needs_max_bytes,
            },
        )].into_iter().chain(trusted_api.then(|| (
            "GITHUB_TOKEN".to_owned(),
            Value::Expr("${{ (github.event_name != 'pull_request' || github.event.pull_request.head.repo.full_name == github.repository) && github.token || '' }}".to_owned()),
        ))).chain([(
            "VELNOR_REPORT_DEFAULT_BRANCH".to_owned(),
            Value::Expr("${{ github.event.repository.default_branch }}".to_owned()),
        )]).chain(publish).collect(),
        ..RenderedStep::generated()
    }
}
