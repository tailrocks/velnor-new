// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use velnor_model::{RELEASE_WORKFLOW_PATH, WORKFLOW_PATH};
use velnor_render::IMAGE_WORKFLOW_PATH;

use super::{ASSET, HANDOFF_SECTION, PRODUCER, ci_view, image_assets_view, release_config_view, steps};
use crate::facts::{TestResult, lock_pinned_tools};
use crate::release_token_order::handoff_holds_the_key_and_token_only_in_the_private_sources_job as invariant;
use crate::release_token_pin::{Rendered, rendered_view};
use crate::token_shapes::Shapes;

fn mints(rendered: &Rendered) -> Result<usize, Box<dyn Error>> {
    let shapes = Shapes::reviewed()?;
    Ok(steps(&rendered.workflow["jobs"][PRODUCER])
        .iter()
        .filter(|step| shapes.is_mint(step))
        .count())
}

#[test]
fn the_release_token_order_invariant_accepts_ci_and_release_trees_with_assets() -> TestResult {
    let config = format!("{HANDOFF_SECTION}{ASSET}");
    let mut ci = ci_view(&["Cargo.toml", "tools/Cargo.toml"], &config)?;
    lock_pinned_tools(&mut ci)?;
    let trees = [
        rendered_view(&ci, &WORKFLOW_PATH)?,
        rendered_view(&release_config_view(&config)?, &RELEASE_WORKFLOW_PATH)?,
        rendered_view(&image_assets_view()?, &IMAGE_WORKFLOW_PATH)?,
    ];
    for tree in &trees {
        invariant(tree)?;
        assert!(mints(tree)? >= 1, "{}", tree.workflow);
    }
    assert!(mints(&trees[0])? >= 2, "the ci tree mints an asset token and a sources token");
    Ok(())
}
