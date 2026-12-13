// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{BaseExpiry, InputsCli, RepoPath};

use crate::helper_steps::restored_targets_step;
use crate::rules::Value;

#[test]
fn restored_fallback_encodes_only_the_own_target() {
    let targets = [
        RepoPath::new("target-a").unwrap_or_else(|e| unreachable!("{e}")),
        RepoPath::new("target-${{").unwrap_or_else(|e| unreachable!("{e}")),
    ];
    let step = restored_targets_step(
        &targets,
        Some(&targets[1]),
        BaseExpiry::Never,
        false,
        InputsCli::Batched,
    );

    assert_eq!(
        step.run.as_deref(),
        Some("velnor-ci restored --targets-env VELNOR_INPUT_TARGETS")
    );
    assert_eq!(
        step.env,
        [(
            "VELNOR_INPUT_TARGETS".to_owned(),
            Value::Text("[\"7461726765742d247b7b\"]".to_owned())
        )]
    );
}

#[test]
fn restored_fallback_encodes_all_targets_without_an_own_target() {
    let targets = [
        RepoPath::new("target-a").unwrap_or_else(|e| unreachable!("{e}")),
        RepoPath::new("target-${{").unwrap_or_else(|e| unreachable!("{e}")),
    ];
    let step = restored_targets_step(&targets, None, BaseExpiry::Never, false, InputsCli::Batched);

    assert_eq!(
        step.run.as_deref(),
        Some("velnor-ci restored --targets-env VELNOR_INPUT_TARGETS")
    );
    assert_eq!(
        step.env,
        [(
            "VELNOR_INPUT_TARGETS".to_owned(),
            Value::Text("[\"7461726765742d61\",\"7461726765742d247b7b\"]".to_owned())
        )]
    );
}
