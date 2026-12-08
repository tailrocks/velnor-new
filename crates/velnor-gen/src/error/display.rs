// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt;

use super::GenerateError;
use velnor_model::HelperVersion;
use velnor_render::RuleViolation;

pub(super) fn fmt_rules(f: &mut fmt::Formatter<'_>, violations: &[RuleViolation]) -> fmt::Result {
    f.write_str("the generated workflow breaks the YAML rules:")?;
    for violation in violations {
        write!(f, "\n  {violation}")?;
    }
    Ok(())
}

pub(super) fn fmt_homebrew_floor(
    f: &mut fmt::Formatter<'_>,
    version: &HelperVersion,
) -> fmt::Result {
    write!(
        f,
        "update-formula.yml runs velnor-ci homebrew update, which velnor-ci {version} lacks; pin a newer release with velnor-gen pin-helper"
    )
}
