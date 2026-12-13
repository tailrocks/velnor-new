// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{AnchorSource, ToolsAnchor, ToolsLocalVerb};

use super::tools_local_step;

#[test]
fn an_unrecorded_anchor_saves_by_the_fixed_key_whichever_save_verb_asks() {
    for anchor in [
        ToolsAnchor::Unanchored,
        ToolsAnchor::Restored(AnchorSource::ThisJob),
    ] {
        let fixed = tools_local_step(
            ToolsLocalVerb::AnchorSave,
            &anchor,
            velnor_model::MISE_VERSION,
            true,
        );
        assert_eq!(
            tools_local_step(
                ToolsLocalVerb::AnchorSaveAttempt,
                &anchor,
                velnor_model::MISE_VERSION,
                true,
            ),
            fixed
        );
    }
}

fn save_key(step: &crate::rules::RenderedStep) -> String {
    step.with
        .iter()
        .find_map(|(name, value)| match (name.as_str(), value) {
            ("key", crate::rules::Value::Expr(key)) => Some(key.clone()),
            _ => None,
        })
        .unwrap_or_default()
}

#[test]
fn a_recorded_anchor_saves_by_the_run_key_or_the_run_attempt_key_as_asked() {
    let run = tools_local_step(
        ToolsLocalVerb::AnchorSave,
        &ToolsAnchor::Recorded,
        velnor_model::MISE_VERSION,
        true,
    );
    let attempt = tools_local_step(
        ToolsLocalVerb::AnchorSaveAttempt,
        &ToolsAnchor::Recorded,
        velnor_model::MISE_VERSION,
        true,
    );
    assert!(save_key(&run).ends_with("-${{ github.run_id }}-${{ github.job }}"));
    assert!(
        save_key(&attempt)
            .ends_with("-${{ github.run_id }}-${{ github.run_attempt }}-${{ github.job }}")
    );
}
