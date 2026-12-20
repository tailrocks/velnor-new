// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value;
use velnor_model::{BaseScope, CacheKey, Host, SourcesRegistry};

use crate::facts::TestResult;
use crate::feature_lanes::lane_view;
use crate::pipeline::workflow;

const DIRECT_HELPER: &str = "0.1.125";
const BELOW_HELPER: &str = "0.1.124";
const LANE: &str = "rust-lane-local-mode-root";
const MIRRORED: &str = "runner = 'mirror-box'\n[crates_mirror]\nrunner = 'mirror-box'\nregistry = 'sparse+https://crates-mirror.velnor-system.svc.cluster.local/index/'\ncainfo = '/opt/velnor/crates-mirror/ca-bundle.pem'\n";
const HOSTED_LANE: &str = "[[test_lane]]\nroot = '.'\nfeatures = ['local-mode']\njob = 'parallel'\nrunner = 'ubuntu-slim'\nhosted = true\n";

fn jobs(config: &str, helper: &str) -> Result<Value, Box<dyn std::error::Error>> {
    let repo = lane_view(helper, config)?;
    Ok(crate::yaml_tree::document(&workflow(&repo)?)?["jobs"].clone())
}

fn step<'a>(job: &'a Value, name: &str) -> Option<&'a Value> {
    job["steps"]
        .as_array()?
        .iter()
        .find(|step| step["name"] == name)
}

fn restored_key(job: &Value) -> Result<String, Box<dyn std::error::Error>> {
    let restore = step(job, "Restore the sources cache").ok_or("no sources restore")?;
    Ok(restore["with"]["key"]
        .as_str()
        .ok_or("no sources key")?
        .to_owned())
}

#[test]
fn a_lane_on_a_runner_that_bypasses_the_mirror_restores_and_saves_its_own_sources_entry()
-> TestResult {
    let jobs = jobs(&format!("{MIRRORED}{HOSTED_LANE}"), DIRECT_HELPER)?;
    let primary = restored_key(&jobs["rust-root"])?;
    let lane = restored_key(&jobs[LANE])?;
    assert!(
        primary.contains("-all.roots-${{ steps.sources_locks"),
        "{primary}"
    );
    assert!(lane.contains("-all.roots.direct-"), "{lane}");
    for job in [&jobs["rust-root"], &jobs[LANE]] {
        assert!(step(job, "Save the sources cache").is_some(), "{job}");
        assert!(
            step(job, "Fetch the sources of every root").is_some(),
            "{job}"
        );
    }
    let restore = &step(&jobs[LANE], "Restore the sources cache").ok_or("no restore")?["with"];
    assert_eq!(
        restore["restore-keys"].as_str(),
        Some("velnor-src-${{ runner.os }}-${{ runner.arch }}-all.roots.direct-")
    );
    Ok(())
}

#[test]
fn a_repository_without_a_mirror_keeps_one_sources_key_in_every_lane() -> TestResult {
    let jobs = jobs(HOSTED_LANE, DIRECT_HELPER)?;
    let primary = restored_key(&jobs["rust-root"])?;
    assert_eq!(primary, restored_key(&jobs[LANE])?);
    assert!(!primary.contains("direct"), "{primary}");
    assert!(step(&jobs[LANE], "Save the sources cache").is_none());
    Ok(())
}

#[test]
fn the_sources_keys_of_the_mirror_and_the_direct_registry_differ() -> TestResult {
    let key = |registry| -> Result<_, Box<dyn std::error::Error>> {
        Ok(velnor_render::render_key(&CacheKey::Sources {
            host: Host,
            lane: crate::cache_budget::cache_root("Cargo.toml"),
            scope: BaseScope::Shared,
            registry,
        }))
    };
    let mirror = key(SourcesRegistry::Primary)?;
    let direct = key(SourcesRegistry::Direct)?;
    assert_ne!(mirror.key, direct.key);
    for (own, other) in [(&mirror, &direct), (&direct, &mirror)] {
        assert!(
            own.restore_keys
                .iter()
                .all(|prefix| !other.key.starts_with(prefix))
        );
    }
    Ok(())
}

#[test]
fn the_cache_budget_classifies_the_direct_sources_key_as_sources() {
    let lock = "a".repeat(64);
    for owner in ["all.roots", "all.roots.direct"] {
        assert_eq!(
            velnor_rust::cache_family(&format!("velnor-src-Linux-X64-{owner}-{lock}")),
            velnor_rust::CacheFamily::Sources
        );
    }
}

#[test]
fn below_the_helper_that_parses_the_direct_key_a_bypassing_lane_restores_no_sources_entry()
-> TestResult {
    let jobs = jobs(&format!("{MIRRORED}{HOSTED_LANE}"), BELOW_HELPER)?;
    let primary = restored_key(&jobs["rust-root"])?;
    assert!(
        primary.contains("-all.roots-${{ steps.sources_locks"),
        "{primary}"
    );
    assert!(step(&jobs["rust-root"], "Save the sources cache").is_some());
    let lane = &jobs[LANE];
    for name in [
        "Hash the sources lockfiles",
        "Restore the sources cache",
        "Save the sources cache",
        "Fetch the sources of every root",
    ] {
        assert!(step(lane, name).is_none(), "{name}");
    }
    assert!(!lane.to_string().contains("sources_root"), "{lane}");
    let caches =
        step(lane, "Report cache telemetry").ok_or("no report")?["env"]["VELNOR_REPORT_CACHES"]
            .as_str()
            .ok_or("no caches")?;
    assert!(!caches.contains("\"sources\""), "{caches}");
    Ok(())
}

#[test]
fn below_the_helper_a_root_job_on_a_runner_that_bypasses_the_mirror_restores_no_sources_entry()
-> TestResult {
    let config = "runner = 'ubuntu-26.04'\nhosted = true\n[crates_mirror]\nrunner = 'mirror-box'\nregistry = 'sparse+https://crates-mirror.velnor-system.svc.cluster.local/index/'\ncainfo = '/opt/velnor/crates-mirror/ca-bundle.pem'\n";
    let jobs = jobs(config, BELOW_HELPER)?;
    let root = &jobs["rust-root"];
    for name in [
        "Hash the sources lockfiles",
        "Restore the sources cache",
        "Save the sources cache",
        "Fetch the sources of every root",
    ] {
        assert!(step(root, name).is_none(), "{name}");
    }
    assert!(!root.to_string().contains("sources_root"), "{root}");
    let direct = self::jobs(config, DIRECT_HELPER)?;
    assert!(restored_key(&direct["rust-root"])?.contains("-all.roots.direct-"));
    Ok(())
}

#[test]
fn a_lane_on_a_reused_self_hosted_runner_never_publishes_the_direct_sources_key() -> TestResult {
    let lane = "[[test_lane]]\nroot = '.'\nfeatures = ['local-mode']\njob = 'parallel'\nrunner = 'lane-box'\n";
    let jobs = jobs(&format!("{MIRRORED}{lane}"), DIRECT_HELPER)?;
    assert!(
        !jobs[LANE].to_string().contains("all.roots.direct"),
        "{}",
        jobs[LANE]
    );
    for name in [
        "Restore the sources cache",
        "Save the sources cache",
        "Fetch the sources of every root",
    ] {
        assert!(step(&jobs[LANE], name).is_none(), "{name}");
    }
    assert!(step(&jobs["rust-root"], "Save the sources cache").is_some());
    Ok(())
}

#[test]
fn a_restoring_test_group_on_a_hosted_runner_reuses_the_build_jobs_sources_entry() -> TestResult {
    let group = "[[test_groups]]\nname = 'shell'\nfilter = 'binary(it)'\nneeds = ['cargo']\nrestore_cache = true\nrunner = 'ubuntu-26.04'\nhosted = true\n";
    let repo = crate::test_groups::view_with(
        &["Cargo.toml"],
        &format!("{MIRRORED}{group}"),
        DIRECT_HELPER,
    )?;
    let jobs = crate::yaml_tree::document(&workflow(&repo)?)?["jobs"].clone();
    let restored = restored_key(&jobs["rust-test-shell"])?;
    assert_eq!(restored, restored_key(&jobs["rust-test"])?, "{restored}");
    assert!(!restored.contains("direct"), "{restored}");
    assert!(step(&jobs["rust-test-shell"], "Save the sources cache").is_none());
    Ok(())
}
