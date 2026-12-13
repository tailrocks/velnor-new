// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use anyhow::{Context, Result, ensure};

use crate::mise_real::real_mise;
use crate::mise_world::World;

const TABLE: &str = include_str!("../../src/native/mise_registry.rs");

fn quoted(text: &str) -> Vec<String> {
    text.split('"')
        .skip(1)
        .step_by(2)
        .map(str::to_owned)
        .collect()
}

fn rows() -> Result<Vec<(String, Vec<String>)>> {
    let body = TABLE
        .split_once("const REGISTRY")
        .and_then(|(_, rest)| rest.split_once("= &["))
        .and_then(|(_, rest)| rest.split_once("];"))
        .map(|(body, _)| body)
        .context("the registry table")?;
    let mut pieces = body.split("&[");
    let mut name = quoted(pieces.next().context("first row")?).pop();
    let mut rows = Vec::new();
    for piece in pieces {
        let (listed, after) = piece.split_once(']').context("end of a row")?;
        rows.push((name.take().context("row name")?, quoted(listed)));
        name = quoted(after).pop();
    }
    Ok(rows)
}

#[test]
fn mise_registry_rows_match_the_pinned_mise() -> Result<()> {
    let world = World::new()?;
    let real = real_mise(&world)?;
    let rows = rows()?;
    ensure!(rows.len() >= 19, "parsed only {} registry rows", rows.len());
    let mut drift = Vec::new();
    for (name, row) in rows.iter().filter(|(name, _)| !name.contains(':')) {
        let output = world
            .control(&real, &world.home(), &[])
            .args(["registry", name])
            .output()
            .with_context(|| format!("run mise registry {name}"))?;
        ensure!(
            output.status.success(),
            "mise registry {name} failed ({}): {}",
            real.version,
            String::from_utf8_lossy(&output.stderr)
        );
        let listed: Vec<String> = String::from_utf8_lossy(&output.stdout)
            .split_whitespace()
            .map(str::to_owned)
            .collect();
        let core = row
            .first()
            .is_some_and(|backend| backend.starts_with("core:"));
        let wanted: Vec<String> = listed
            .iter()
            .filter(|backend| !core || backend.starts_with("core:"))
            .cloned()
            .collect();
        if wanted != *row {
            drift.push(format!(
                "{name}: table {row:?}, mise {} lists {listed:?}",
                real.version
            ));
        }
    }
    ensure!(drift.is_empty(), "{}", drift.join("\n"));
    Ok(())
}
