// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt::Write;
use std::process::Command;

use super::CONFIG_LIMIT;
use crate::cli::CheckDetectedArgs;
use crate::error::CiError;
use crate::homebrew_verify::DetectRow;
use crate::io::{open_regular, read_limited};

const URL_VARIABLE: &str = "HOMEBREW_VELNOR_URL";
const TAG_VARIABLE: &str = "HOMEBREW_VELNOR_TAG";
const EXPRESSION: &str = "url = ENV.fetch(\"HOMEBREW_VELNOR_URL\"); tag = ENV[\"HOMEBREW_VELNOR_TAG\"]; puts(tag ? Version.detect(url, tag: tag) : Version.detect(url))";

fn read_record(path: &std::path::Path) -> Result<Vec<DetectRow>, CiError> {
    let file = open_regular(path)
        .ok_or_else(|| CiError::new(format!("{} is not a regular file", path.display())))?;
    let bytes = read_limited(file, CONFIG_LIMIT)
        .map_err(|error| CiError::new(format!("cannot read {}: {error}", path.display())))?;
    serde_json::from_slice(&bytes)
        .map_err(|error| CiError::new(format!("{} is not a record: {error}", path.display())))
}

fn detect(row: &DetectRow) -> Result<String, String> {
    let mut command = Command::new("brew");
    command
        .args(["ruby", "-e", EXPRESSION])
        .env(URL_VARIABLE, &row.url)
        .env_remove("GITHUB_TOKEN")
        .env_remove("GH_TOKEN");
    match &row.tag {
        Some(tag) => command.env(TAG_VARIABLE, tag),
        None => command.env_remove(TAG_VARIABLE),
    };
    let output = command
        .output()
        .map_err(|error| format!("cannot run brew: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "brew ruby failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

pub(super) fn check(args: &CheckDetectedArgs) -> Result<String, CiError> {
    let mut report = String::new();
    let mut failures = Vec::new();
    for row in read_record(&args.record)? {
        match detect(&row) {
            Ok(detected) if detected == row.expected => {
                let _ = writeln!(report, "{}: {} detects {detected}", row.formula, row.asset);
            }
            Ok(detected) => failures.push(format!(
                "{}: {} detects {detected}, expected {}",
                row.formula, row.asset, row.expected
            )),
            Err(message) => failures.push(format!("{}: {}: {message}", row.formula, row.asset)),
        }
    }
    if failures.is_empty() {
        Ok(report)
    } else {
        Err(CiError::new(failures.join("\n")))
    }
}
