// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::archive::{Archive, MANIFEST, REAL, digest};
use super::harness::{Job, Rig, TAG};
use crate::registry_fake::{Flavor, Flaws, Tamper};

#[test]
fn a_rerun_against_a_complete_registry_sends_no_write_and_keeps_the_digest() {
    let rig = Rig::new("rerun");
    let first = rig.push(&Job::new(REAL).attested().both());
    assert!(first.result.is_ok(), "{}", first.report());
    let writes = rig.writes();
    assert!(writes > 0);
    let second = rig.push(&Job::new(REAL).attested().both());
    assert!(second.result.is_ok(), "{}", second.report());
    assert_eq!(rig.writes(), writes, "the rerun wrote nothing");
    assert_eq!(second.output, first.output);
    assert_eq!(
        second.output,
        format!("digest={}\n", Archive::unpack(REAL).root_digest())
    );
}

#[test]
fn a_half_seeded_registry_receives_only_the_missing_blobs() {
    let archive = Archive::unpack(REAL);
    let rig = Rig::new("half");
    let seeded = archive.plain_blobs();
    let (kept, missing) = seeded.split_at(seeded.len() / 2);
    for (_, data) in kept {
        rig.ghcr.seed_blob(data);
    }
    let outcome = rig.push(&Job::new(REAL).attested());
    assert!(outcome.result.is_ok(), "{}", outcome.report());
    let uploaded: Vec<String> = rig
        .ghcr
        .writes()
        .into_iter()
        .filter(|seen| seen.method == "PUT" && seen.url.contains("/blobs/uploads/"))
        .map(|seen| seen.url)
        .collect();
    for (id, _) in missing {
        let hex = id.trim_start_matches("sha256:");
        assert!(
            uploaded.iter().any(|url| url.contains(hex)),
            "{id} uploaded"
        );
    }
    for (id, _) in kept {
        let hex = id.trim_start_matches("sha256:");
        assert!(
            !uploaded.iter().any(|url| url.contains(hex)),
            "{id} was already present"
        );
    }
    assert_eq!(
        outcome.output,
        format!("digest={}\n", archive.root_digest())
    );
}

#[test]
fn a_blob_with_the_right_digest_but_the_wrong_length_is_not_skipped() {
    let rig = Rig::with("longer", Flaws::default(), Flaws::default());
    let archive = Archive::unpack(REAL);
    let rig_flawed = Rig::with(
        "longer-flawed",
        Flaws {
            tamper: Tamper::BlobHeadLength,
            ..Flaws::default()
        },
        Flaws::default(),
    );
    for (_, data) in archive.plain_blobs() {
        rig.ghcr.seed_blob(&data);
        rig_flawed.ghcr.seed_blob(&data);
    }
    let control = rig.push(&Job::new(REAL).attested());
    assert!(control.result.is_ok(), "{}", control.report());
    let outcome = rig_flawed.push(&Job::new(REAL).attested());
    assert_eq!(
        outcome.result,
        Err("Registry size HEAD verification failed.".to_owned()),
        "a longer blob must fail the run"
    );
    assert_eq!(outcome.output, "");
    assert!(rig_flawed.ghcr.tags().is_empty());
}

#[test]
fn a_tag_that_names_another_digest_is_moved_and_reported() {
    let archive = Archive::unpack(REAL);
    let root = archive.root_digest();
    let other = br#"{"schemaVersion":2,"mediaType":"application/vnd.oci.image.manifest.v1+json","config":{},"layers":[]}"#;
    let previous = digest(other);

    let rig = Rig::new("moved");
    rig.ghcr.seed_tag(TAG, other, MANIFEST);
    let outcome = rig.push(&Job::new(REAL).attested());
    assert!(outcome.result.is_ok(), "{}", outcome.report());
    assert_eq!(rig.ghcr.tags().get(TAG), Some(&root));
    assert!(
        outcome
            .report()
            .contains(&format!("moved from {previous} to {root}")),
        "{}",
        outcome.report()
    );
    assert_eq!(outcome.output, format!("digest={root}\n"));

    let again = rig.push(&Job::new(REAL).attested());
    assert!(!again.report().contains("moved"), "{}", again.report());
    assert_eq!(Flavor::Ghcr.api(), "ghcr.io");
}
