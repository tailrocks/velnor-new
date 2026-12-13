// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{MbxDeclaration, MbxRule, mbx_declaration, standard_wrapper, strip_mbx_routing};

use super::mise_committed::CONFIG;
use super::mise_lock::refuse;
use super::mise_policy::require_pinned_mbx;
use crate::exec::ExecError;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum CargoRoute {
    Plain,
    PinnedMbx,
}

pub(super) fn require_standard_wrappers(config: &toml::Table) -> Result<(), ExecError> {
    let refused = match config.get("wrappers") {
        None => None,
        Some(toml::Value::Table(wrappers)) => wrappers
            .iter()
            .find(|(name, wrapper)| name.as_str() != "cargo" || !standard_wrapper(wrapper))
            .map(|(name, _)| format!("wrappers.{name}")),
        Some(_) => Some("wrappers".to_owned()),
    };
    match refused {
        Some(name) => Err(refuse(&format!("{CONFIG} key '{name}'"))),
        None => Ok(()),
    }
}

pub(super) fn route(
    source: &str,
    config: &toml::Table,
    lock: &toml::Table,
) -> Result<(CargoRoute, Option<String>), ExecError> {
    if mbx_declaration([config], MbxRule::Strict) != MbxDeclaration::Declared {
        return Ok((CargoRoute::Plain, None));
    }
    require_pinned_mbx(config, lock)?;
    let stripped = strip_mbx_routing(source)
        .map_err(|error| ExecError::Invalid(format!("{CONFIG} is not valid TOML: {error}")))?;
    Ok((CargoRoute::PinnedMbx, Some(stripped)))
}
