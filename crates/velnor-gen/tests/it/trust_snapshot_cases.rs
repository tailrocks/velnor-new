// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::Path;

use crate::facts::TestResult;
use crate::golden::files_under;
use crate::io::Scratch;
use crate::trust_configs::rendered;
use crate::trust_snapshot::{sync, update_wanted};
use crate::trust_window::SNAPSHOT_DIR;

#[test]
fn every_committed_trust_snapshot_equals_the_head_render() -> TestResult {
    let failures = sync(Path::new(SNAPSHOT_DIR), &rendered()?, update_wanted()?)?;
    assert!(
        failures.is_empty(),
        "run `UPDATE_TRUST_SNAPSHOTS=1 cargo nextest run -p velnor-gen` and review the diff of trust_snapshots/\n{}",
        failures.join("\n")
    );
    Ok(())
}

#[test]
fn a_changed_missing_or_extra_snapshot_file_is_a_mismatch_that_names_it() -> TestResult {
    let generated = rendered()?;
    let scratch = Scratch::new("trust-snapshot-store")?;
    let dir = scratch.repo().join("snapshots");
    assert_eq!(sync(&dir, &generated, true)?, Vec::<String>::new());
    assert_eq!(sync(&dir, &generated, false)?, Vec::<String>::new());

    let changed = dir.join("pinned-generator.json");
    let text = fs::read_to_string(&changed)?;
    let edited = text.replacen("\"name\":\"Checkout\"", "\"name\":\"Checkoutx\"", 1);
    assert_ne!(edited, text);
    fs::write(&changed, edited)?;
    let failures = sync(&dir, &generated, false)?;
    assert!(failures.len() == 1 && failures[0].contains("pinned-generator.json"), "{failures:?}");
    fs::write(&changed, text)?;

    fs::remove_file(dir.join("handoff-1-root.json"))?;
    let failures = sync(&dir, &generated, false)?;
    assert!(failures.len() == 1 && failures[0].contains("handoff-1-root.json"), "{failures:?}");
    sync(&dir, &generated, true)?;

    fs::write(dir.join("orphan.json"), "{}\n")?;
    let failures = sync(&dir, &generated, false)?;
    assert!(failures.len() == 1 && failures[0].contains("orphan.json"), "{failures:?}");
    Ok(())
}

#[test]
fn a_second_update_leaves_every_byte_unchanged_and_the_check_clean() -> TestResult {
    let generated = rendered()?;
    let scratch = Scratch::new("trust-snapshot-idempotent")?;
    let dir = scratch.repo().join("snapshots");
    sync(&dir, &generated, true)?;
    let first = files_under(&dir)?;
    assert!(first.len() > 10, "{}", first.len());
    sync(&dir, &generated, true)?;
    assert_eq!(files_under(&dir)?, first);
    assert_eq!(sync(&dir, &generated, false)?, Vec::<String>::new());
    Ok(())
}
