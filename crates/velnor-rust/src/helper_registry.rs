// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{JobId, LintJob, LintKind, LintPlacement, RepoPath, RepoView, RustCiConfig};

use crate::error::{DetectError, Reason};

const HELPER_REGISTRY: RepoPath = RepoPath::from_static("crates/velnor-gen/helper-gates.tsv");
const HELPER_GATE_SOURCE: RepoPath =
    RepoPath::from_static("crates/velnor-model/src/helper_gate.rs");

pub(crate) fn add_helper_gates(
    view: &RepoView,
    config: &mut RustCiConfig,
) -> Result<(), DetectError> {
    match (
        view.tracked_paths.contains(&HELPER_REGISTRY),
        view.tracked_paths.contains(&HELPER_GATE_SOURCE),
    ) {
        (true, _) => {
            insert_job(config);
            Ok(())
        }
        (false, true) => Err(DetectError::invalid(
            &HELPER_REGISTRY,
            Reason::HelperRegistryRequired(HELPER_GATE_SOURCE),
        )),
        (false, false) => Ok(()),
    }
}

fn insert_job(config: &mut RustCiConfig) {
    config
        .lint
        .retain(|lint| lint.id.as_str() != "lint-helper-gates");
    let before_generated = config
        .lint
        .iter()
        .position(|lint| matches!(lint.kind, LintKind::GeneratedCheck { .. }))
        .unwrap_or(config.lint.len());
    config.lint.insert(
        before_generated,
        LintJob {
            id: JobId::from_static("lint-helper-gates"),
            name: "Helper gates".to_owned(),
            timeout_minutes: 15,
            inputs: Vec::new(),
            plan_gated: false,
            placement: LintPlacement::Lane,
            kind: LintKind::MiseTask {
                task: "./scripts/run-helper-gates.ts".to_owned(),
                tools: vec!["bun".to_owned()],
            },
        },
    );
}
