// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_ci::homebrew::{Limits, UpdateError, UpdateMode};
use velnor_release::ReleaseTarget;
use velnor_release::homebrew::Existing;

use super::fakes::{FakeVerifier, none};
use super::world::{SUMS_ID, World};

fn limits(world: &World) -> Limits {
    let archive = world
        .archives
        .iter()
        .map(|(_, _, id)| world.bodies[id].len() as u64)
        .max()
        .unwrap_or_default();
    Limits {
        sums: world.bodies[&SUMS_ID].len() as u64,
        download: archive,
        ..Limits::RELEASE
    }
}

#[test]
fn the_production_limits_are_the_documented_ones() {
    assert_eq!(Limits::RELEASE.sums, 1 << 20);
    assert_eq!(Limits::RELEASE.download, 256 << 20);
    assert_eq!(Limits::RELEASE.expanded, 1 << 30);
    assert_eq!(Limits::RELEASE.binary, 512 << 20);
}

#[test]
fn each_download_is_asked_for_within_its_own_limit_and_a_larger_answer_fails_before_attestation() {
    let world = World::taskrock();
    let exact = limits(&world);
    let (source, verifier) = (world.source(), FakeVerifier::default());
    world
        .run_with(
            UpdateMode::Dispatch(&world.tag),
            &Existing::Absent,
            &source,
            &verifier,
            &exact,
        )
        .unwrap_or_else(|e| unreachable!("{e}"));
    let asked = source.asset_requests();
    assert_eq!(asked[0], (SUMS_ID, exact.sums));
    assert!(asked[1..].iter().all(|(_, limit)| *limit == exact.download));
    assert_eq!(asked.len(), 5);

    let tight_sums = Limits {
        sums: exact.sums - 1,
        ..exact
    };
    let (source, verifier) = (world.source(), FakeVerifier::default());
    let refused = world.run_with(
        UpdateMode::Dispatch(&world.tag),
        &Existing::Absent,
        &source,
        &verifier,
        &tight_sums,
    );
    assert!(matches!(refused, Err(UpdateError::Ci(_))));
    assert_eq!(source.asset_requests().len(), 1);

    let largest = world
        .archives
        .iter()
        .max_by_key(|(_, _, id)| world.bodies[id].len())
        .map_or(ReleaseTarget::LinuxX64, |(target, _, _)| *target);
    let tight_archive = Limits {
        download: exact.download - 1,
        ..exact
    };
    let (source, verifier) = (world.source(), FakeVerifier::default());
    let refused = world.run_with(
        UpdateMode::Dispatch(&world.tag),
        &Existing::Absent,
        &source,
        &verifier,
        &tight_archive,
    );
    assert!(matches!(refused, Err(UpdateError::Ci(_))), "{largest:?}");
    none(verifier.names());
}
