// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::fs;
use std::path::Path;

use crate::trust_snapshot::UPDATE_SWITCH;

pub(crate) fn sets_update_switch(text: &str) -> Result<bool, toml::de::Error> {
    let config: toml::Table = text.parse()?;
    Ok(config
        .get("env")
        .and_then(toml::Value::as_table)
        .is_some_and(|env| env.keys().any(|key| key.eq_ignore_ascii_case(UPDATE_SWITCH))))
}

pub(crate) fn forbidden_cargo_env(root: &Path) -> Result<Vec<String>, Box<dyn Error>> {
    let mut found = Vec::new();
    for name in ["config.toml", "config"] {
        let path = root.join(".cargo").join(name);
        if let Ok(text) = fs::read_to_string(&path)
            && sets_update_switch(&text).map_err(|error| format!("{}: {error}", path.display()))?
        {
            found.push(path.display().to_string());
        }
    }
    Ok(found)
}
