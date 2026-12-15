// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{ASSET, HANDOFF_SECTION, PRODUCER, ci, image_with_assets, release, steps};
use crate::facts::TestResult;
use crate::release_token_order::handoff_holds_the_key_and_token_only_in_the_private_sources_job as invariant;

#[test]
fn the_release_token_order_invariant_accepts_ci_and_release_trees_with_assets() -> TestResult {
    let config = format!("{HANDOFF_SECTION}{ASSET}");
    let trees = [
        ci(&["Cargo.toml", "tools/Cargo.toml"], &config)?,
        release(&config)?,
        image_with_assets()?,
    ];
    for tree in &trees {
        invariant(tree)?;
        let tokens = steps(&tree["jobs"][PRODUCER])
            .iter()
            .filter(|step| step["run"].as_str().is_some_and(|run| run.contains("app-token ")))
            .count();
        assert!(tokens >= 1, "{tree}");
    }
    let tokens = steps(&trees[0]["jobs"][PRODUCER])
        .iter()
        .filter(|step| step["run"].as_str().is_some_and(|run| run.contains("app-token ")))
        .count();
    assert!(tokens >= 2, "the ci tree mints an asset token and a sources token");
    Ok(())
}
