// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};

use crate::facts::TestResult;
use crate::token_attacks::mint_spelling;
use crate::token_identity::NON_MINTING_USES;

fn files_under(dir: &Path) -> Result<Vec<PathBuf>, Box<dyn Error>> {
    let mut found = Vec::new();
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            found.extend(files_under(&path)?);
        } else {
            found.push(path);
        }
    }
    Ok(found)
}

#[test]
fn a_local_action_allowed_without_a_mint_shape_holds_no_mint_spelling() -> TestResult {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut scanned = 0;
    for local in NON_MINTING_USES.iter().filter(|uses| uses.starts_with("./")) {
        for file in files_under(&root.join(local))? {
            let text = String::from_utf8_lossy(&fs::read(&file)?).into_owned();
            assert_eq!(mint_spelling(&text), None, "{} could mint a token", file.display());
            scanned += 1;
        }
    }
    assert!(scanned >= 6, "{scanned}");
    Ok(())
}
