// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_gen::expected_with_notes;

use crate::facts::TestResult;
use crate::private_sources::{SECTION, private_repo};

const ROOTS: &[&str] = &["Cargo.toml", "tools/Cargo.toml"];
const SHA: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn assets() -> String {
    format!(
        "[[release_assets]]\nrepo = 'acme/fixtures'\ntag = 'fixtures-2026.11.1'\nasset = 'dataset.tar.zst'\nsha256 = '{SHA}'\ndest = 'tests/fixtures/dataset'\n"
    )
}

fn minted_notes(notes: &[String]) -> Vec<&String> {
    notes
        .iter()
        .filter(|note| note.contains("mint the App token"))
        .collect()
}

#[test]
fn an_older_helper_without_private_sources_or_release_assets_is_not_warned_about() -> TestResult {
    let repo = private_repo(ROOTS, "", "0.1.110")?;
    let (_, notes) = expected_with_notes(&repo)?;
    assert!(minted_notes(&notes).is_empty(), "{notes:?}");
    Ok(())
}

#[test]
fn a_helper_that_mints_first_is_not_warned_about() -> TestResult {
    for helper in ["0.1.111", "0.1.112"] {
        let repo = private_repo(ROOTS, &format!("{SECTION}{}", assets()), helper)?;
        let (_, notes) = expected_with_notes(&repo)?;
        assert!(minted_notes(&notes).is_empty(), "{helper}: {notes:?}");
    }
    Ok(())
}
