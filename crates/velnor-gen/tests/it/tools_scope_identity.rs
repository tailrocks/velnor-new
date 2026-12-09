// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;

use velnor_model::{
    AnchorSource, CacheKey, RepoFacts, RepoView, StepKind, ToolsAnchor, ToolsLocalVerb, ToolsScope,
};

use crate::facts::TestResult;
use crate::pipeline::{pin_helper, view};

pub(super) fn fixture() -> Result<RepoView, Box<dyn std::error::Error>> {
    let config = b"shape = \"lint-test\"\nrunner = \"ubuntu-26.04\"\nhosted = true\nmbx_shared_store = true\n[[workspace_groups]]\nname = \"tools\"\nroots = [\"tools/a\", \"tools/b\"]\n";
    let mut repo = view(
        &[
            "tools/a/Cargo.toml",
            "tools/b/Cargo.toml",
            "standalone-a/Cargo.toml",
            "standalone-b/Cargo.toml",
            "matching/Cargo.toml",
            "other/Cargo.toml",
        ],
        Some(config),
    )?;
    let toolchain = crate::facts::path("rust-toolchain.toml")?;
    repo.tracked_paths.insert(toolchain.clone());
    repo.files.insert(
        toolchain,
        b"[toolchain]\nchannel = \"1.99.1\"\ntargets = [\"x86_64-unknown-linux-gnu\", \"x86_64-unknown-linux-musl\", \"wasm32-unknown-unknown\", \"aarch64-unknown-linux-gnu\"]\n".to_vec(),
    );
    for (file, target) in [
        ("tools/a/.cargo/config.toml", "x86_64-unknown-linux-musl"),
        ("tools/b/.cargo/config.toml", "wasm32-unknown-unknown"),
        (
            "standalone-a/.cargo/config.toml",
            "x86_64-unknown-linux-musl",
        ),
        ("standalone-b/.cargo/config.toml", "wasm32-unknown-unknown"),
        (
            "matching/.cargo/config.toml",
            "[\"x86_64-unknown-linux-gnu\", \"x86_64-unknown-linux-musl\", \"wasm32-unknown-unknown\"]",
        ),
        ("other/.cargo/config.toml", "aarch64-unknown-linux-gnu"),
    ] {
        let file = crate::facts::path(file)?;
        repo.tracked_paths.insert(file.clone());
        let value = if target.starts_with('[') {
            target.to_owned()
        } else {
            format!("\"{target}\"")
        };
        repo.files
            .insert(file, format!("[build]\ntarget = {value}\n").into_bytes());
    }
    pin_helper(&mut repo, "0.1.112")?;
    Ok(repo)
}
fn targets(job: &velnor_model::Job) -> BTreeSet<String> {
    job.steps
        .iter()
        .filter_map(|step| match &step.kind {
            StepKind::RustTargets(targets) => Some(targets.iter().cloned()),
            _ => None,
        })
        .flatten()
        .collect()
}

fn cache_scopes(job: &velnor_model::Job) -> Vec<&ToolsScope> {
    job.steps
        .iter()
        .flat_map(|step| match &step.kind {
            StepKind::CacheRestore(CacheKey::ScopedTools { scope, .. })
            | StepKind::CacheLookup(CacheKey::ScopedTools { scope, .. })
            | StepKind::CacheSave(CacheKey::ScopedTools { scope, .. }) => vec![scope],
            StepKind::ReportCaches {
                caches,
                saved,
                unsuppressed,
                ..
            } => caches
                .iter()
                .chain(saved)
                .chain(unsuppressed)
                .filter_map(|key| match key {
                    CacheKey::ScopedTools { scope, .. } => Some(scope),
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        })
        .collect()
}

fn cache_keys(job: &velnor_model::Job) -> Vec<&CacheKey> {
    job.steps
        .iter()
        .flat_map(|step| match &step.kind {
            StepKind::CacheRestore(key) | StepKind::CacheLookup(key) | StepKind::CacheSave(key) => {
                vec![key]
            }
            StepKind::ReportCaches {
                caches,
                saved,
                unsuppressed,
                ..
            } => caches.iter().chain(saved).chain(unsuppressed).collect(),
            _ => Vec::new(),
        })
        .filter(|key| matches!(key, CacheKey::Tools { .. } | CacheKey::ScopedTools { .. }))
        .collect()
}

fn restore_keys(job: &velnor_model::Job) -> Vec<CacheKey> {
    job.steps
        .iter()
        .filter_map(|step| match &step.kind {
            StepKind::CacheRestore(key) if is_tools_key(key) => Some(key.clone()),
            _ => None,
        })
        .collect()
}

fn save_keys(job: &velnor_model::Job) -> Vec<CacheKey> {
    job.steps
        .iter()
        .filter_map(|step| match &step.kind {
            StepKind::CacheSave(key) if is_tools_key(key) => Some(key.clone()),
            _ => None,
        })
        .collect()
}

fn lookup_keys(job: &velnor_model::Job) -> Vec<CacheKey> {
    job.steps
        .iter()
        .filter_map(|step| match &step.kind {
            StepKind::CacheLookup(key) if is_tools_key(key) => Some(key.clone()),
            _ => None,
        })
        .collect()
}

fn is_tools_key(key: &CacheKey) -> bool {
    matches!(key, CacheKey::Tools { .. } | CacheKey::ScopedTools { .. })
}

fn anchor_matches_scope(
    plan: &velnor_model::WorkflowPlan,
    anchor: &ToolsAnchor,
    expected: &ToolsScope,
) -> bool {
    match anchor {
        ToolsAnchor::Restored(AnchorSource::Job(source)) => plan
            .jobs
            .iter()
            .find(|job| &job.id == source)
            .is_some_and(|job| {
                let targets = targets(job);
                !targets.is_empty() && ToolsScope::new(targets) == *expected
            }),
        _ => true,
    }
}

#[test]
fn target_install_sets_scope_every_tools_identity_and_only_equal_sets_share() -> TestResult {
    let facts = velnor_rust::detect(&fixture()?)?;
    let plan = velnor_rust::plan_with_test_tools_scopes(&facts);

    let target_set = |names: &[&str]| -> BTreeSet<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    };
    let a = target_set(&["x86_64-unknown-linux-musl"]);
    let b = target_set(&["wasm32-unknown-unknown"]);
    let union = target_set(&["wasm32-unknown-unknown", "x86_64-unknown-linux-musl"]);
    let other = target_set(&["aarch64-unknown-linux-gnu"]);
    let scoped: Vec<_> = plan
        .jobs
        .iter()
        .filter_map(|job| {
            let targets = targets(job);
            (!targets.is_empty()).then_some((job, targets))
        })
        .collect();
    assert!(scoped.iter().any(|(_, targets)| *targets == a));
    assert!(scoped.iter().any(|(_, targets)| *targets == b));
    assert!(scoped.iter().any(|(_, targets)| *targets == union));
    assert!(scoped.iter().any(|(_, targets)| *targets == other));

    let a_scope = ToolsScope::new(a.clone());
    let b_scope = ToolsScope::new(b.clone());
    let union_scope = ToolsScope::new(union.clone());
    let other_scope = ToolsScope::new(other.clone());
    assert_ne!(a_scope, b_scope);
    assert_ne!(union_scope, other_scope);
    for (job, installed) in &scoped {
        let expected = if *installed == a {
            &a_scope
        } else if *installed == b {
            &b_scope
        } else if *installed == union {
            &union_scope
        } else {
            assert_eq!(*installed, other);
            &other_scope
        };
        let keys = cache_keys(job);
        assert!(!keys.is_empty(), "{} has no tools cache identity", job.id);
        assert!(
            keys.iter().all(|key| match key {
                CacheKey::ScopedTools { scope, anchor, .. } => {
                    scope == expected && anchor_matches_scope(&plan, anchor, expected)
                }
                CacheKey::Tools { .. } => false,
                _ => true,
            }),
            "{}: {keys:?}",
            job.id
        );
        let restores = restore_keys(job);
        let saves = save_keys(job);
        let lookups = lookup_keys(job);
        assert!(!restores.is_empty(), "{} has no tools restore", job.id);
        assert!(!saves.is_empty(), "{} has no tools save", job.id);
        assert!(!lookups.is_empty(), "{} has no tools lookup", job.id);
        for (verb, keys) in [("restore", restores), ("save", saves), ("lookup", lookups)] {
            assert!(
                keys.iter().all(|key| match key {
                    CacheKey::ScopedTools { scope, anchor, .. } => {
                        scope == expected && anchor_matches_scope(&plan, anchor, expected)
                    }
                    _ => false,
                }),
                "{} {verb}: {keys:?}",
                job.id
            );
        }
        assert!(cache_scopes(job).iter().all(|scope| *scope == expected));
        assert!(
            job.steps.iter().all(|step| match &step.kind {
                StepKind::ToolsLocal(_, anchor, Some(scope)) => {
                    scope == expected && anchor_matches_scope(&plan, anchor, expected)
                }
                StepKind::ToolsLocal(_, _, None) => false,
                _ => true,
            }),
            "{} has an unscoped node or anchor step",
            job.id
        );
        assert!(
            job.steps.iter().any(|step| {
                matches!(
                    step.kind,
                    StepKind::ToolsLocal(
                        ToolsLocalVerb::AnchorFind | ToolsLocalVerb::AnchorFindAttempt,
                        _,
                        Some(ref scope)
                    ) if scope == expected
                )
            }),
            "{} has no scoped anchor lookup",
            job.id
        );
    }
    for job in plan.jobs.iter().filter(|job| targets(job).is_empty()) {
        assert!(
            cache_keys(job)
                .iter()
                .all(|key| matches!(key, CacheKey::Tools { .. })),
            "{}",
            job.id
        );
        assert!(
            job.steps.iter().all(|step| match &step.kind {
                StepKind::ToolsLocal(_, _, scope) => scope.is_none(),
                _ => true,
            }),
            "{}",
            job.id
        );
    }

    let group_union = scoped
        .iter()
        .find(|(job, installed)| *installed == union && job.id.as_str().contains("tools"))
        .ok_or("no grouped union job")?;
    let matching_root = scoped
        .iter()
        .find(|(job, installed)| *installed == union && job.id.as_str().contains("matching"))
        .ok_or("no equal target set on the separate root")?;
    assert_ne!(group_union.0.id, matching_root.0.id);
    assert_eq!(restore_keys(group_union.0), restore_keys(matching_root.0));
    assert_eq!(save_keys(group_union.0), save_keys(matching_root.0));
    assert_eq!(lookup_keys(group_union.0), lookup_keys(matching_root.0));
    for (job, _) in [group_union, matching_root] {
        assert!(cache_scopes(job).iter().all(|scope| *scope == &union_scope));
    }

    let rendered = velnor_render::render(&plan).map_err(|errors| format!("{errors:?}"))?;
    let workflow = rendered.values().next().ok_or("no rendered workflow")?;
    let yaml: serde_json::Value = serde_saphyr::from_str(workflow)?;
    for (job, installed) in &scoped {
        let expected = if *installed == a {
            &a_scope
        } else if *installed == b {
            &b_scope
        } else if *installed == union {
            &union_scope
        } else {
            &other_scope
        };
        let id = job.id.as_str();
        let rendered_job = &yaml["jobs"][id];
        let block = serde_json::to_string(rendered_job)?;
        assert!(
            block.contains(&format!("scope{}-", expected.identity())),
            "{id} has no rendered tools scope"
        );
    }
    Ok(())
}

#[test]
fn production_planning_stays_unscoped_until_the_helper_capability_is_released() -> TestResult {
    let repo = fixture()?;
    let facts: RepoFacts = velnor_rust::detect(&repo)?;
    let plan = velnor_rust::plan(&facts);
    for job in &plan.jobs {
        assert!(cache_scopes(job).is_empty(), "{}", job.id);
        assert!(
            cache_keys(job)
                .iter()
                .all(|key| matches!(key, CacheKey::Tools { .. })),
            "{}",
            job.id
        );
        assert!(
            job.steps.iter().all(|step| match &step.kind {
                StepKind::ToolsLocal(_, _, scope) => scope.is_none(),
                _ => true,
            }),
            "{}",
            job.id
        );
    }
    let workflow = crate::pipeline::workflow(&repo)?;
    for targets in [
        vec!["x86_64-unknown-linux-musl"],
        vec!["wasm32-unknown-unknown"],
        vec!["wasm32-unknown-unknown", "x86_64-unknown-linux-musl"],
        vec!["aarch64-unknown-linux-gnu"],
    ] {
        let scope = ToolsScope::new(targets);
        assert!(!workflow.contains(&format!("scope{}-", scope.identity())));
    }
    Ok(())
}
