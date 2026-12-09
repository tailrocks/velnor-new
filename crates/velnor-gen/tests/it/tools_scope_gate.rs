// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{CacheKey, StepKind, ToolsScope};

use crate::facts::TestResult;

#[test]
fn render_refuses_absent_or_stale_scoped_tools_routes() -> TestResult {
    let facts = velnor_rust::detect(&crate::tools_scope_identity::fixture()?)?;
    let mut plan = velnor_rust::plan_with_test_tools_scopes(&facts);
    let job = plan
        .jobs
        .iter_mut()
        .find(|job| {
            job.steps.iter().any(|step| {
                matches!(step.kind, StepKind::CacheRestore(CacheKey::ScopedTools { .. }))
            })
        })
        .ok_or("no scoped tools cache consumer")?;
    let route = job
        .steps
        .iter_mut()
        .find(|step| matches!(step.kind, StepKind::ToolsLocal(_, _, Some(_))))
        .ok_or("no planned scoped tools route")?;
    if let StepKind::ToolsLocal(_, _, scope) = &mut route.kind {
        *scope = None;
    }
    let errors = velnor_render::render(&plan).expect_err("absent route used an unscoped anchor");
    assert_refused(&errors);

    let mut stale = velnor_rust::plan_with_test_tools_scopes(&facts);
    let job = stale
        .jobs
        .iter_mut()
        .find(|job| {
            job.steps.iter().any(|step| {
                matches!(step.kind, StepKind::CacheRestore(CacheKey::ScopedTools { .. }))
            })
        })
        .ok_or("no scoped tools cache consumer")?;
    let route = job
        .steps
        .iter_mut()
        .find(|step| matches!(step.kind, StepKind::ToolsLocal(_, _, Some(_))))
        .ok_or("no planned scoped tools route")?;
    if let StepKind::ToolsLocal(_, _, scope) = &mut route.kind {
        *scope = Some(ToolsScope::new(["stale-target"]));
    }
    let errors = velnor_render::render(&stale).expect_err("stale route was accepted");
    assert_refused(&errors);
    Ok(())
}

fn assert_refused(errors: &[velnor_render::RuleViolation]) {
    assert!(
        errors.iter().any(|error| error
            .to_string()
            .contains("scoped tools cache has no matching scoped tools route")),
        "{errors:?}"
    );
}
