// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::archive::{Archive, REAL};
use super::harness::{Job, Rig, TAG};
use crate::registry_fake::{Fake, Flaws};

fn failing(ghcr: Option<usize>, hub: Option<usize>) -> Rig {
    let flaws = |at| Flaws {
        fail_write: at,
        ..Flaws::default()
    };
    Rig::with("faults", flaws(ghcr), flaws(hub))
}

fn state(
    fake: &Fake,
) -> (
    Vec<String>,
    Vec<String>,
    std::collections::BTreeMap<String, String>,
) {
    (fake.blobs(), fake.manifests(), fake.tags())
}

#[test]
fn a_write_that_fails_anywhere_leaves_no_tag_and_no_output_and_a_rerun_converges() {
    let clean = Rig::new("clean");
    let baseline = clean.push(&Job::new(REAL).attested().both());
    assert!(baseline.result.is_ok(), "{}", baseline.report());
    assert_eq!(baseline.output.matches("digest=").count(), 1);
    let root = Archive::unpack(REAL).root_digest();
    let (ghcr_writes, hub_writes) = (clean.ghcr.writes().len(), clean.hub.writes().len());
    assert!(
        ghcr_writes >= 8 && hub_writes >= 8,
        "{ghcr_writes} {hub_writes}"
    );

    for (hub, count) in [(false, ghcr_writes), (true, hub_writes)] {
        for index in 0..count {
            let rig = if hub {
                failing(None, Some(index))
            } else {
                failing(Some(index), None)
            };
            let failed = if hub { &rig.hub } else { &rig.ghcr };
            let label = format!("{} write {index}", if hub { "hub" } else { "ghcr" });
            let outcome = rig.push(&Job::new(REAL).attested().both());
            assert!(outcome.result.is_err(), "{label}: {}", outcome.report());
            assert_eq!(outcome.output, "", "{label}");
            assert!(
                failed.tags().is_empty(),
                "{label}: no tag after a failed write"
            );

            let rerun = rig.push(&Job::new(REAL).attested().both());
            assert!(rerun.result.is_ok(), "{label}: {}", rerun.report());
            assert_eq!(rerun.output, format!("digest={root}\n"), "{label}");
            for (fake, reference) in [(&rig.ghcr, &clean.ghcr), (&rig.hub, &clean.hub)] {
                assert_eq!(fake.tags().get(TAG), Some(&root), "{label}");
                assert_eq!(state(fake), state(reference), "{label}: converged");
            }
        }
    }
}
