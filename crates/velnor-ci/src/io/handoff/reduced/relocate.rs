// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::Path;

use serde_json::Value;

use super::fail;
use super::package::uri_path;
use crate::error::CiError;

fn relocate_value(value: &mut Value, from: &str, from_uri: &str, to: &str, to_uri: &str) {
    match value {
        Value::String(text) => {
            if let Some(rest) = text.strip_prefix(from)
                && (rest.is_empty() || rest.starts_with('/'))
            {
                *text = format!("{to}{rest}");
                return;
            }
            let uri_prefix = format!("path+file://{from_uri}");
            if let Some(rest) = text.strip_prefix(&uri_prefix)
                && (rest.is_empty() || rest.starts_with('#') || rest.starts_with('/'))
            {
                *text = format!("path+file://{to_uri}{rest}");
            }
        }
        Value::Array(items) => {
            for item in items {
                relocate_value(item, from, from_uri, to, to_uri);
            }
        }
        Value::Object(map) => {
            for item in map.values_mut() {
                relocate_value(item, from, from_uri, to, to_uri);
            }
        }
        _ => {}
    }
}

pub(crate) fn relocate(tree: &Path) -> Result<(), CiError> {
    let path = tree.join("metadata.json");
    let text =
        fs::read_to_string(&path).map_err(|e| fail(format!("read {}: {e}", path.display())))?;
    let mut value: Value =
        serde_json::from_str(&text).map_err(|e| fail(format!("metadata JSON: {e}")))?;
    let from = value["workspace_root"]
        .as_str()
        .ok_or_else(|| fail("metadata has no workspace_root"))?
        .to_owned();
    let to = tree.to_string_lossy().into_owned();
    if from != to {
        let from_uri = uri_path(Path::new(&from));
        let to_uri = uri_path(tree);
        relocate_value(&mut value, &from, &from_uri, &to, &to_uri);
        let body = serde_json::to_vec(&value).map_err(|e| fail(format!("metadata JSON: {e}")))?;
        fs::write(&path, body).map_err(|e| fail(format!("write {}: {e}", path.display())))?;
    }
    Ok(())
}
