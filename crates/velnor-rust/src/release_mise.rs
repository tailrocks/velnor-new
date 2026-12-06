// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use toml::Value;
use velnor_model::RepoView;

use crate::error::{DetectError, Reason};
use crate::mbx_layout::standard_wrapper;
use crate::mise::MISE_CONFIGS;
use crate::toml_file::table;

const WRAPPERS: &str = "wrappers";
const MBX_WRAPPER: &str = "cargo";

pub fn reject_release_mise_wrappers(view: &RepoView) -> Result<(), DetectError> {
    for config in &MISE_CONFIGS {
        let Some(bytes) = view.files.get(config) else {
            continue;
        };
        let parsed = table(bytes).map_err(|reason| DetectError::invalid(config, reason))?;
        let refused = match parsed.get(WRAPPERS) {
            None => None,
            Some(Value::Table(wrappers)) => wrappers
                .iter()
                .find(|(name, wrapper)| name.as_str() != MBX_WRAPPER || !standard_wrapper(wrapper))
                .map(|(name, _)| format!("{WRAPPERS}.{name}")),
            Some(_) => Some(WRAPPERS.to_owned()),
        };
        if let Some(name) = refused {
            return Err(DetectError::invalid(
                config,
                Reason::MiseOverridesFlags(name),
            ));
        }
    }
    Ok(())
}
