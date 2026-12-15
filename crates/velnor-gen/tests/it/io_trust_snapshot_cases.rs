// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::Path;

use crate::facts::TestResult;
use crate::golden::files_under;
use crate::io::Scratch;
use crate::trust_configs::rendered;
use crate::io_trust_snapshot::{compare, update_wanted, write};
use crate::io_trust_window::SNAPSHOT_DIR;

#[test]
fn every_committed_trust_snapshot_equals_the_head_render() -> TestResult {
    let failures = compare(Path::new(SNAPSHOT_DIR), &rendered()?)?;
    assert!(
        failures.is_empty(),
        "run `UPDATE_TRUST_SNAPSHOTS=1 cargo nextest run --locked -p velnor-gen --test it --run-ignored only -E 'test(write_the_trust_snapshots)' and review the diff of trust_snapshots/\n{}",
        failures.join("\n")
    );
    Ok(())
}

#[test]
#[ignore = "writes the reviewed trust snapshots on request"]
fn write_the_trust_snapshots() -> TestResult {
    assert!(update_wanted()?);
    write(Path::new(SNAPSHOT_DIR), &rendered()?)
}

#[test]
fn a_changed_missing_or_extra_snapshot_file_is_a_mismatch_that_names_it() -> TestResult {
    let generated = rendered()?;
    let scratch = Scratch::new("trust-snapshot-store")?;
    let dir = scratch.repo().join("snapshots");
    write(&dir, &generated)?;
    assert_eq!(compare(&dir, &generated)?, Vec::<String>::new());

    let changed = dir.join("pinned-generator.json");
    let text = fs::read_to_string(&changed)?;
    let edited = text.replacen("\"name\":\"Checkout\"", "\"name\":\"Checkoutx\"", 1);
    assert_ne!(edited, text);
    fs::write(&changed, edited)?;
    let failures = compare(&dir, &generated)?;
    assert!(failures.len() == 1 && failures[0].contains("pinned-generator.json"), "{failures:?}");
    fs::write(&changed, text)?;

    fs::remove_file(dir.join("handoff-1-root.json"))?;
    let failures = compare(&dir, &generated)?;
    assert!(failures.len() == 1 && failures[0].contains("handoff-1-root.json"), "{failures:?}");
    write(&dir, &generated)?;

    fs::write(dir.join("orphan.json"), "{}\n")?;
    let failures = compare(&dir, &generated)?;
    assert!(failures.len() == 1 && failures[0].contains("orphan.json"), "{failures:?}");
    Ok(())
}

#[test]
fn a_second_update_leaves_every_byte_unchanged_and_the_check_clean() -> TestResult {
    let generated = rendered()?;
    let scratch = Scratch::new("trust-snapshot-idempotent")?;
    let dir = scratch.repo().join("snapshots");
    write(&dir, &generated)?;
    let first = files_under(&dir)?;
    assert!(first.len() > 10, "{}", first.len());
    write(&dir, &generated)?;
    assert_eq!(files_under(&dir)?, first);
    assert_eq!(compare(&dir, &generated)?, Vec::<String>::new());
    Ok(())
}
