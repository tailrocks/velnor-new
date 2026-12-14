// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::Path;

use crate::error::CiError;
use crate::metrics::{METRICS_SCHEMA_VERSION, RunMetrics};

pub fn write_metrics(path: &Path, metrics: &RunMetrics) -> Result<(), CiError> {
    let json = serde_json::to_string_pretty(metrics)
        .map_err(|e| CiError::new(format!("cannot encode metrics: {e}")))?;
    fs::write(path, json + "\n")
        .map_err(|e| CiError::new(format!("cannot write {}: {e}", path.display())))
}

pub fn read_metrics(path: &Path) -> Result<RunMetrics, CiError> {
    let text = fs::read_to_string(path)
        .map_err(|e| CiError::new(format!("cannot read {}: {e}", path.display())))?;
    let metrics: RunMetrics = serde_json::from_str(&text)
        .map_err(|e| CiError::new(format!("{} is not a metrics file: {e}", path.display())))?;
    if metrics.schema_version != METRICS_SCHEMA_VERSION {
        return Err(CiError::new(format!(
            "{} uses unsupported metrics schema version {}; expected {METRICS_SCHEMA_VERSION}",
            path.display(),
            metrics.schema_version
        )));
    }
    Ok(metrics)
}
