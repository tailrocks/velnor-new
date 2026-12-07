// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_ci::homebrew::{ApiRelease, Outcome, UpdateMode, UpdateReport, select_release};
use velnor_release::homebrew::{Archive, CrateMetadata, Existing, ReleaseFacts, Version};

mod archives;
mod archives_headers;
mod cli_candidate;
mod cli_listing;
mod cli_run;
pub(crate) mod cli_server;
mod cli_workspace;
pub(crate) mod fakes;
mod limits;
mod refusals;
mod refusals_assets;
pub(crate) mod world;

use self::fakes::{Call, FakeVerifier, none};
use self::world::{COMMIT, RENDER_ORDER, World};

fn updated(report: &UpdateReport) -> Option<&str> {
    match &report.outcome {
        Outcome::Updated(updated) => Some(updated.text.as_str()),
        _ => None,
    }
}

fn release(tag: &str, draft: bool, prerelease: bool) -> ApiRelease {
    ApiRelease {
        tag_name: tag.to_owned(),
        name: None,
        draft,
        prerelease,
        assets: Vec::new(),
    }
}

#[test]
fn a_verified_release_renders_the_documented_formula_and_a_rerun_changes_nothing() {
    let world = World::taskrock();
    let (source, verifier) = (world.source(), FakeVerifier::default());
    let report = world
        .run(
            UpdateMode::Dispatch("v0.4.1"),
            &Existing::Absent,
            &source,
            &verifier,
        )
        .unwrap_or_else(|e| unreachable!("{e}"));
    let text = updated(&report).unwrap_or_default().to_owned();
    assert_eq!(text, world.expected("taskrock"));
    let existing =
        Existing::classify(&text, &world.formula).unwrap_or_else(|e| unreachable!("{e}"));
    let again = world
        .run(
            UpdateMode::Dispatch("v0.4.1"),
            &existing,
            &world.source(),
            &FakeVerifier::default(),
        )
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(again.outcome, Outcome::Unchanged);
}

#[test]
fn rendered_formula_checksums_match_the_sha256sums_rows() {
    let world = World::taskrock();
    let report = world
        .run(
            UpdateMode::Dispatch("v0.4.1"),
            &Existing::Absent,
            &world.source(),
            &FakeVerifier::default(),
        )
        .unwrap_or_else(|e| unreachable!("{e}"));
    let text = updated(&report).unwrap_or_default();
    let sums = String::from_utf8_lossy(&world.bodies[&world::SUMS_ID]);
    for target in RENDER_ORDER {
        let name = world.name_of(target);
        let suffix = format!("  {name}");
        let row = sums
            .lines()
            .find(|line| line.ends_with(suffix.as_str()))
            .unwrap_or_else(|| unreachable!("missing fixture sums row: {name}"));
        let Some((sha256, _)) = row.split_once("  ") else {
            unreachable!("invalid fixture sums row: {row}");
        };
        assert_formula_platform_block(text, &world, target, sha256);
    }
}

#[test]
fn rendered_formula_keeps_swapped_sha256sums_digests_in_their_platform_blocks() {
    let world = World::taskrock();
    let sums = String::from_utf8_lossy(&world.bodies[&world::SUMS_ID]).into_owned();
    let arm = world.name_of(velnor_release::ReleaseTarget::MacosArm64);
    let intel = world.name_of(velnor_release::ReleaseTarget::MacosX64);
    let arm_suffix = format!("  {arm}");
    let intel_suffix = format!("  {intel}");
    let arm_row = sums
        .lines()
        .find(|line| line.ends_with(arm_suffix.as_str()))
        .unwrap_or_else(|| unreachable!("missing fixture sums row: {arm}"));
    let intel_row = sums
        .lines()
        .find(|line| line.ends_with(intel_suffix.as_str()))
        .unwrap_or_else(|| unreachable!("missing fixture sums row: {intel}"));
    let Some((arm_sha256, _)) = arm_row.split_once("  ") else {
        unreachable!("invalid fixture sums row: {arm_row}");
    };
    let Some((intel_sha256, _)) = intel_row.split_once("  ") else {
        unreachable!("invalid fixture sums row: {intel_row}");
    };
    let swapped_arm_row = format!("{intel_sha256}  {arm}");
    let swapped_intel_row = format!("{arm_sha256}  {intel}");
    let swapped = sums
        .replace(arm_row, swapped_arm_row.as_str())
        .replace(intel_row, swapped_intel_row.as_str());
    let mut archives = std::collections::BTreeMap::new();
    for target in RENDER_ORDER {
        let name = world.name_of(target);
        let suffix = format!("  {name}");
        let row = swapped
            .lines()
            .find(|line| line.ends_with(suffix.as_str()))
            .unwrap_or_else(|| unreachable!("missing fixture sums row: {name}"));
        let Some((sha256, _)) = row.split_once("  ") else {
            unreachable!("invalid fixture sums row: {row}");
        };
        archives.insert(
            target,
            Archive {
                name,
                sha256: sha256.to_owned(),
            },
        );
    }
    let release = ReleaseFacts {
        tag: world.tag.clone(),
        commit: COMMIT.to_owned(),
        version: Version::parse("0.4.1").unwrap_or_else(|| unreachable!("a version")),
        archives,
    };
    let metadata = CrateMetadata::from_manifests(
        "crates/taskrock/Cargo.toml",
        &world.files["crates/taskrock/Cargo.toml"],
        Some(("Cargo.toml", &world.files["Cargo.toml"])),
    )
    .unwrap_or_else(|e| unreachable!("{e}"));
    let text =
        velnor_release::homebrew::render_formula(&world.formula, &world.tap, &release, &metadata)
            .unwrap_or_else(|e| unreachable!("{e}"));

    assert_formula_platform_block(
        &text,
        &world,
        velnor_release::ReleaseTarget::MacosArm64,
        intel_sha256,
    );
    assert_formula_platform_block(
        &text,
        &world,
        velnor_release::ReleaseTarget::MacosX64,
        arm_sha256,
    );
}

fn assert_formula_platform_block(
    text: &str,
    world: &World,
    target: velnor_release::ReleaseTarget,
    sha256: &str,
) {
    let name = world.name_of(target);
    let url = format!(
        "https://github.com/{}/releases/download/{}/{}",
        world.formula.source, world.tag, name
    );
    let block = format!("      url \"{url}\"\n      sha256 \"{sha256}\"\n    end");
    assert!(text.contains(&block), "expected platform block for {name}");
}

#[test]
fn every_archive_is_attested_in_render_order_against_the_one_resolved_commit() {
    let world = World::taskrock();
    let (source, verifier) = (world.source(), FakeVerifier::default());
    world
        .run(
            UpdateMode::Dispatch("v0.4.1"),
            &Existing::Absent,
            &source,
            &verifier,
        )
        .unwrap_or_else(|e| unreachable!("{e}"));
    let expected: Vec<String> = RENDER_ORDER
        .into_iter()
        .map(|target| world.name_of(target))
        .collect();
    assert_eq!(verifier.names(), expected);
    for seen in verifier.seen.borrow().iter() {
        assert_eq!(seen.source, "tailrocks/taskrock");
        assert_eq!(seen.signer, ".github/workflows/release.yml");
        assert_eq!(seen.commit, COMMIT);
    }
    let tags: Vec<Call> = source
        .calls()
        .into_iter()
        .filter(|call| matches!(call, Call::TagCommit(_)))
        .collect();
    assert_eq!(tags, vec![Call::TagCommit("v0.4.1".to_owned()); 2]);
    assert_eq!(
        source.file_requests(),
        [
            "crates/taskrock/Cargo.toml",
            "crates/Cargo.toml",
            "Cargo.toml"
        ]
    );
}

#[test]
fn a_prefixed_tag_form_renders_the_version_hint_and_unrelated_sums_rows_are_ignored() {
    let world = World::velnor_gen();
    let report = world
        .run(
            UpdateMode::Schedule,
            &Existing::Absent,
            &world.source(),
            &FakeVerifier::default(),
        )
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(
        updated(&report),
        Some(world.expected("velnor-gen").as_str())
    );
}

#[test]
fn the_version_placeholder_of_an_asset_expands_before_lookup_checksum_and_rendering() {
    let formula = world::config(
        "name = \"widget\"\nsource = \"acme/widget\"\nsigner = \".github/workflows/release.yml\"\ntag = \"v{{ version }}\"\n",
        "linux-x64 = \"widget-{{ version }}-x86_64-unknown-linux-musl.tar.gz\"\n",
    );
    let mut world = World::new(formula, "v1.2.3", "1.2.3");
    world.files.insert(
        "Cargo.toml".to_owned(),
        "[package]\nname = \"widget\"\ndescription = \"Widget.\"\nhomepage = \"https://example.test\"\nlicense = \"MIT\"\n"
            .to_owned(),
    );
    let report = world
        .run(
            UpdateMode::Dispatch("v1.2.3"),
            &Existing::Absent,
            &world.source(),
            &FakeVerifier::default(),
        )
        .unwrap_or_else(|e| unreachable!("{e}"));
    let text = updated(&report).unwrap_or_default();
    assert!(text.contains("/v1.2.3/widget-1.2.3-x86_64-unknown-linux-musl.tar.gz\""));
    assert!(!text.contains("{{"));
}

#[test]
fn selection_takes_the_newest_semver_of_the_tag_form() {
    let world = World::velnor_gen();
    let listing = [
        release("tools-v0.1.9", false, false),
        release("tools-v0.1.10", false, false),
        release("v0.1.80", false, false),
        release("rust-ci-v0.1.82", false, false),
        release("binary-abc", false, false),
        release("tools-v0.1.11", true, false),
        release("tools-v0.1.12", false, true),
    ];
    let chosen = select_release(&world.formula, &listing).map(|release| release.tag_name.as_str());
    assert_eq!(chosen, Some("tools-v0.1.10"));
    let reversed: Vec<ApiRelease> = listing.iter().rev().cloned().collect();
    let chosen = select_release(&world.formula, &reversed).map(|release| release.tag_name.as_str());
    assert_eq!(chosen, Some("tools-v0.1.10"));
    assert!(select_release(&world.formula, &listing[2..6]).is_none());
}

#[test]
fn a_schedule_over_a_listing_without_a_match_reports_it_and_asks_for_nothing_else() {
    let mut world = World::velnor_gen();
    world.release.tag_name = "v0.1.80".to_owned();
    let source = world.source();
    let report = world
        .run(
            UpdateMode::Schedule,
            &Existing::Absent,
            &source,
            &FakeVerifier::default(),
        )
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(report.outcome, Outcome::NoMatchingRelease);
    assert_eq!(source.calls(), vec![Call::Releases]);
}

#[test]
fn a_schedule_skips_a_release_that_lacks_an_archive_while_a_dispatch_refuses_it() {
    let mut world = World::velnor_gen();
    let missing = world.name_of(velnor_release::ReleaseTarget::MacosX64);
    world.release.assets.retain(|asset| asset.name != missing);
    let (source, verifier) = (world.source(), FakeVerifier::default());
    let report = world
        .run(UpdateMode::Schedule, &Existing::Absent, &source, &verifier)
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(
        report.outcome,
        Outcome::SkippedMissingAsset {
            tag: world.tag.clone(),
            asset: missing.clone(),
        }
    );
    assert_eq!(source.requests_beyond_the_listing(), 0);
    none(verifier.names());
    let refused = world.run(
        UpdateMode::Dispatch(&world.tag),
        &Existing::Absent,
        &world.source(),
        &FakeVerifier::default(),
    );
    assert!(matches!(
        refused,
        Err(velnor_ci::homebrew::UpdateError::MissingAsset { asset, .. }) if asset == missing
    ));
    world.release.assets.clear();
    let bare = world
        .run(
            UpdateMode::Schedule,
            &Existing::Absent,
            &world.source(),
            &FakeVerifier::default(),
        )
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(matches!(bare.outcome, Outcome::SkippedMissingAsset { .. }));
}
