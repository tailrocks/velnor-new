// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::Path;

use crate::facts::TestResult;
use crate::token_shapes::Shapes;
use crate::token_shapes_real::every_rendering;
use crate::token_shapes_record::{SHAPE_FILES, observe, recorded};

#[test]
#[ignore = "rewrites the reviewed token shape files; run with `mise run token-shapes`"]
fn write_the_token_shape_files() -> TestResult {
    let files = recorded(&observe(Shapes::reviewed()?, &every_rendering()?)?)?;
    for (name, text) in SHAPE_FILES.iter().zip(&files) {
        fs::write(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/token_shapes").join(name), text)?;
    }
    Ok(())
}
