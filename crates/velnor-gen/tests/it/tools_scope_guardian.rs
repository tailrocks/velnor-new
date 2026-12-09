// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{AnchorSource, PlanFrom, StepKind, ToolsAnchor, ToolsLocalVerb};

use crate::facts::TestResult;

#[test]
fn routed_local_consumer_is_excluded_from_plan_anchor_read_gate() -> TestResult {
    let facts = velnor_rust::detect(&crate::tools_scope_identity::fixture()?)?;
    let plan = velnor_rust::plan_with_test_tools_scopes(&facts);
    let plan_job = plan
        .jobs
        .iter()
        .find(|job| job.id.as_str() == "plan")
        .ok_or("no plan job")?;
    let shared = plan
        .jobs
        .iter()
        .find(|job| {
            job.id.as_str().contains("matching")
                && job.steps.iter().any(|step| {
                    matches!(&step.kind, StepKind::ToolsLocal(_, ToolsAnchor::Restored(AnchorSource::Job(source)), _) if source == &plan_job.id)
                })
        })
        .ok_or("no shared plan anchor consumer")?;
    let routed = plan
        .jobs
        .iter()
        .find(|job| {
            job.id.as_str().contains("standalone")
                && job.steps.iter().any(|step| {
                    matches!(
                        step.kind,
                        StepKind::ToolsLocal(_, ToolsAnchor::Restored(AnchorSource::ThisJob), _)
                    )
                })
        })
        .ok_or("no routed local consumer")?;
    let read = plan_job
        .steps
        .iter()
        .find(|step| {
            matches!(
                step.kind,
                StepKind::ToolsLocal(
                    ToolsLocalVerb::AnchorFind | ToolsLocalVerb::AnchorFindAttempt,
                    _,
                    _
                )
            )
        })
        .ok_or("no plan anchor find")?;
    let mut shared_gate = shared.gate.clone().ok_or("shared consumer has no gate")?;
    shared_gate.from = PlanFrom::ThisJob;
    assert_eq!(read.any_gate, vec![shared_gate]);
    assert!(routed.steps.iter().any(|step| {
        matches!(
            step.kind,
            StepKind::ToolsLocal(_, ToolsAnchor::Restored(AnchorSource::ThisJob), _)
        )
    }));
    Ok(())
}

#[test]
fn plan_anchor_read_is_omitted_when_routing_leaves_no_consumer() -> TestResult {
    let mut repo = crate::tools_scope_identity::fixture()?;
    for file in ["matching/Cargo.toml", "matching/.cargo/config.toml"] {
        let path = crate::facts::path(file)?;
        repo.tracked_paths.remove(&path);
        repo.files.remove(&path);
    }
    let facts = velnor_rust::detect(&repo)?;
    let plan = velnor_rust::plan_with_test_tools_scopes(&facts);
    let rendered = velnor_render::render(&plan).map_err(|errors| format!("{errors:?}"))?;
    let workflow = rendered.values().next().ok_or("no rendered workflow")?;
    let yaml: serde_json::Value = serde_saphyr::from_str(workflow)?;
    let reads = yaml["jobs"]["plan"]["steps"]
        .as_array()
        .ok_or("no plan steps")?
        .iter()
        .filter(|step| {
            step["name"].as_str().is_some_and(|name| {
                (name.starts_with("Find") && name.contains("anchor")) || name == "Read the anchor"
            })
        })
        .count();
    assert_eq!(reads, 0);
    Ok(())
}
