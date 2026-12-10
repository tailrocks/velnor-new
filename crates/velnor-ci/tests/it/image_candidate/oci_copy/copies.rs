// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::archive::{Archive, INDEX, MANIFEST, REAL, REAL_PLAIN};
use super::harness::{Job, Rig, TAG};
use super::model::Model;
use crate::registry_fake::{Fake, Flavor};

fn assert_copied(fake: &Fake, archive: &Archive) {
    let root = archive.root_digest();
    assert_eq!(fake.tags().get(TAG), Some(&root));
    let manifests = archive.manifests();
    let mut held = fake.manifests();
    let mut expected: Vec<String> = manifests.iter().map(|(id, ..)| id.clone()).collect();
    held.sort();
    expected.sort();
    assert_eq!(held, expected, "exactly the archive's manifests");
    for (id, data, media) in &manifests {
        assert_eq!(
            fake.manifest(id),
            Some((data.clone(), media.clone())),
            "{id}"
        );
    }
    let blobs = archive.plain_blobs();
    assert_eq!(
        fake.blobs().len(),
        blobs.len(),
        "exactly the archive's blobs"
    );
    for (id, data) in blobs {
        assert_eq!(fake.blob(&id), Some(data), "{id}");
    }
}

fn assert_graph_whole_when_tagged(fake: &Fake, archive: &Archive) {
    let snapshots = fake.tag_snapshots();
    assert!(!snapshots.is_empty(), "the tag was written");
    for snapshot in snapshots {
        for (id, ..) in archive.manifests() {
            assert!(
                snapshot.manifests.contains(&id),
                "manifest {id} is held when {} is written",
                snapshot.tag
            );
        }
        for (id, _) in archive.plain_blobs() {
            assert!(
                snapshot.blobs.contains(&id),
                "blob {id} is held when {} is written",
                snapshot.tag
            );
        }
    }
}

#[test]
fn an_attested_archive_is_copied_with_its_root_digest_and_every_manifest_and_blob() {
    let rebuilt = Model::real().rebuilt();
    let mut shapes = Vec::new();
    for (label, bytes) in [("real", REAL.to_vec()), ("rebuilt", rebuilt.bytes())] {
        let rig = Rig::new(label);
        let outcome = rig.push(&Job::new(&bytes).attested());
        assert!(outcome.result.is_ok(), "{label}: {}", outcome.report());
        let archive = Archive::unpack(&bytes);
        assert_graph_whole_when_tagged(&rig.ghcr, &archive);
        assert_copied(&rig.ghcr, &archive);
        assert_eq!(
            outcome.output,
            format!("digest={}\n", archive.root_digest())
        );
        let mut media: Vec<String> = rig
            .ghcr
            .manifests()
            .iter()
            .filter_map(|id| rig.ghcr.manifest(id))
            .map(|(_, media)| media)
            .collect();
        media.sort();
        shapes.push((media, rig.ghcr.blobs().len()));
        let root = rig.ghcr.manifest(&archive.root_digest());
        assert_eq!(root.map(|(_, media)| media).as_deref(), Some(INDEX));
    }
    assert_eq!(
        shapes[0], shapes[1],
        "the rebuilt archive pushes what the real one pushes"
    );
    assert_eq!(shapes[0].0, [INDEX, MANIFEST, MANIFEST]);
    assert_eq!(shapes[0].1, 5);
}

#[test]
fn a_plain_image_is_copied_by_tag_when_no_attestations_are_expected() {
    for (label, bytes) in [
        ("real", REAL_PLAIN.to_vec()),
        ("rebuilt", Model::plain().rebuilt().bytes()),
    ] {
        let rig = Rig::new(label);
        let outcome = rig.push(&Job::new(&bytes));
        assert!(outcome.result.is_ok(), "{label}: {}", outcome.report());
        let archive = Archive::unpack(&bytes);
        assert_copied(&rig.ghcr, &archive);
        assert_eq!(rig.ghcr.manifests().len(), 1);
        assert_eq!(
            rig.ghcr
                .manifest(&archive.root_digest())
                .map(|(_, media)| media)
                .as_deref(),
            Some(MANIFEST)
        );
        assert_eq!(
            outcome.output,
            format!("digest={}\n", archive.root_digest())
        );
    }
}

#[test]
fn two_registries_receive_the_same_digest_and_only_their_own_credential() {
    let rig = Rig::new("two");
    let outcome = rig.push(&Job::new(REAL).attested().both());
    assert!(outcome.result.is_ok(), "{}", outcome.report());
    let archive = Archive::unpack(REAL);
    assert_copied(&rig.ghcr, &archive);
    assert_copied(&rig.hub, &archive);
    assert_eq!(
        outcome.output,
        format!("digest={}\n", archive.root_digest())
    );
    for (fake, flavor) in [(&rig.ghcr, Flavor::Ghcr), (&rig.hub, Flavor::Hub)] {
        let allowed = [flavor.basic(), flavor.bearer()];
        let seen = fake.seen();
        assert!(!seen.is_empty());
        for request in seen {
            if let Some(authorization) = request.authorization {
                assert!(
                    allowed.contains(&authorization),
                    "{flavor:?} {}",
                    request.url
                );
            }
            assert!(
                request.url.contains(flavor.api())
                    || request.url.contains(flavor.token_host())
                    || request.url.contains(flavor.cdn()),
                "{}",
                request.url
            );
        }
    }
}
