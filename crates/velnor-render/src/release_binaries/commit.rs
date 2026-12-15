// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{BinaryPlan, RenderedStep, Trust, commit_output, variables};

pub const SAME_COMMIT_RUN: &str = "test -n \"$COMMIT\" -a \"$CHECKED_OUT\" = \"$COMMIT\"";

pub(super) fn tag_commit(binary: &BinaryPlan) -> String {
    format!(
        "${{{{ needs.tag.outputs.{} }}}}",
        commit_output(&binary.package)
    )
}

pub(super) fn same_commit(binary: &BinaryPlan) -> RenderedStep {
    let expected = tag_commit(binary);
    let name = "Check that the tag is on the verified commit itself";
    RenderedStep {
        env: variables(&[
            ("COMMIT", &expected),
            ("CHECKED_OUT", "${{ steps.source.outputs.commit }}"),
        ]),
        ..RenderedStep::command(
            name.to_owned(),
            SAME_COMMIT_RUN.to_owned(),
            Trust::Generated,
        )
    }
}
