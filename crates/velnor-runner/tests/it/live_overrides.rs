// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use anyhow::{Context, Result, ensure};

#[test]
fn every_live_row_a_nextest_override_names_exists() -> Result<()> {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let config: toml::Value = toml::from_str(&std::fs::read_to_string(
        manifest.join("../../.config/nextest.toml"),
    )?)?;
    let overrides = config["profile"]["default"]["overrides"]
        .as_array()
        .context("the default profile has no overrides")?;
    let mut named = 0;
    for filter in overrides
        .iter()
        .filter_map(|entry| entry["filter"].as_str())
        .filter(|filter| filter.contains("binary(sandbox_live)"))
    {
        for row in filter.split("test(=").skip(1) {
            let (module, name) = row
                .split(')')
                .next()
                .and_then(|path| path.split_once("::"))
                .context("an override names a row without its module")?;
            let source =
                std::fs::read_to_string(manifest.join(format!("tests/sandbox_live/{module}.rs")))
                    .with_context(|| format!("read the live module {module}"))?;
            ensure!(
                source.contains(&format!("fn {name}(")),
                "the override names {module}::{name}, which no live row has"
            );
            named += 1;
        }
    }
    ensure!(named > 0, "no override names a live row");
    Ok(())
}
