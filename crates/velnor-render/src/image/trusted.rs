// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{LintSyntax, MiseBinary};

use crate::image::{ImageWorkflow, rendered_image};
use crate::rules::RuleViolation;
use crate::token_trust::trusted_steps;

pub fn trusted_image_steps(
    workflow: &ImageWorkflow<'_>,
    mise: Option<&MiseBinary>,
    syntax: LintSyntax,
) -> Result<String, Vec<RuleViolation>> {
    rendered_image(workflow, mise).map(|rendered| trusted_steps(&rendered, syntax))
}
